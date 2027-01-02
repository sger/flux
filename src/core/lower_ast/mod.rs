/// Direct AST → Core IR lowering (runs immediately after HM type inference).
///
/// This is the primary Core IR entry point. By operating directly on the typed
/// AST rather than the intermediate `IrTopLevelItem` representation, it:
///
/// 1. Puts Core IR in the right pipeline position:
///    `HM inference → Core IR → passes → backend lowering`
///
/// 2. Gives every binder access to its HM-inferred type (via `hm_expr_types`),
///    enabling type-driven passes such as:
///    - Emitting `IAdd`/`IDiv` instead of generic `Add`/`Div`
///    - Deciding which values need reference-count operations
///    - Detecting integer vs float arithmetic
///
/// All surface Flux constructs (sugar, n-ary functions, multi-argument calls,
/// pattern matching, effects) are desugared into the ~12-variant `CoreExpr`.
use std::collections::HashMap;

use crate::{
    diagnostics::position::Span,
    syntax::{
        Identifier,
        block::Block,
        expression::{ExprId, Expression},
        program::Program,
        statement::Statement,
    },
    types::{infer_type::InferType, type_subst::TypeSubst},
};

use super::{
    CoreAlt, CoreBinder, CoreDef, CoreExpr, CoreLit, CorePrimOp, CoreProgram, CoreTopLevelItem,
};

mod binder_resolution;
mod dict_params;
mod emit;
mod expression;
mod instantiate;
mod pattern;
mod typing;

use binder_resolution::{resolve_program_binders, validate_program_binders};

// ── Public entry point ────────────────────────────────────────────────────────

/// Lower a typed Flux `Program` into a `CoreProgram`.
///
/// `hm_expr_types` maps every `ExprId` (assigned by the parser) to its
/// HM-inferred type. The lowering uses this to guide type-directed decisions.
pub fn lower_program_ast(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
) -> CoreProgram {
    lower_program_ast_with_interner(program, hm_expr_types, None)
}

/// Lower with an optional interner for resolving source-level type annotations
/// on function return types.  When the interner is available, annotated return
/// types (e.g. `-> Int`) can fill in `CoreDef::result_ty` even when HM
/// inference leaves the type unresolved (common for recursive functions).
pub fn lower_program_ast_with_interner(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
    interner: Option<&crate::syntax::interner::Interner>,
) -> CoreProgram {
    lower_program_ast_full(program, hm_expr_types, interner, None)
}

/// Lower with both interner and TypeEnv for typed binder creation.
/// With a TypeEnv, function parameters get their inferred types. Without one
/// they have none, and an untyped binder is held as a tagged word.
pub fn lower_program_ast_full(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
    interner: Option<&crate::syntax::interner::Interner>,
    type_env: Option<&crate::types::type_env::TypeEnv>,
) -> CoreProgram {
    lower_program_ast_complete(program, hm_expr_types, interner, type_env, None)
}

/// Lower with interner, TypeEnv, and inference's records for typed binders.
/// This is the most complete entry point — all optional context is available.
pub fn lower_program_ast_complete(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
    interner: Option<&crate::syntax::interner::Interner>,
    type_env: Option<&crate::types::type_env::TypeEnv>,
    records: Option<&crate::ast::type_infer::TypeRecords>,
) -> CoreProgram {
    lower_program_ast_with_class_env(program, hm_expr_types, interner, type_env, records, None)
}

/// Lower with all context including ClassEnv for compile-time class method dispatch.
/// When ClassEnv is available, calls to class methods are resolved to mangled
/// instance functions at compile time, eliminating runtime `type_of()` dispatch.
pub fn lower_program_ast_with_class_env(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
    interner: Option<&crate::syntax::interner::Interner>,
    type_env: Option<&crate::types::type_env::TypeEnv>,
    records: Option<&crate::ast::type_infer::TypeRecords>,
    class_env: Option<&crate::types::class_env::ClassEnv>,
) -> CoreProgram {
    lower_program_ast_with_evidence(
        program,
        hm_expr_types,
        interner,
        type_env,
        records,
        class_env,
        None,
        None,
    )
    .0
}

#[cfg(test)]
thread_local! {
    /// How many programs this test thread has lowered to Core.
    static LOWERINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many programs `f` lowers to Core, and what it returns.
#[cfg(test)]
pub(crate) fn count_lowerings<R>(f: impl FnOnce() -> R) -> (usize, R) {
    let before = LOWERINGS.with(std::cell::Cell::get);
    let result = f();
    (LOWERINGS.with(std::cell::Cell::get) - before, result)
}

/// The complete entry point: everything above, plus the solver's evidence.
///
/// `evidence` is the whole-program [`EvidenceMap`](crate::types::evidence::EvidenceMap).
/// Only the compiler has one; every other entry point passes `None`, and then
/// no dictionaries are passed at all. Dictionary parameters, arguments and
/// method calls come from it alone (0.0.8 plan, step 1e), and a site it gives
/// no usable answer for is one of the returned internal errors.
#[allow(clippy::too_many_arguments)]
pub fn lower_program_ast_with_evidence(
    program: &Program,
    hm_expr_types: &HashMap<ExprId, InferType>,
    interner: Option<&crate::syntax::interner::Interner>,
    type_env: Option<&crate::types::type_env::TypeEnv>,
    records: Option<&crate::ast::type_infer::TypeRecords>,
    class_env: Option<&crate::types::class_env::ClassEnv>,
    evidence: Option<&crate::types::evidence::EvidenceMap>,
    member_schemes: Option<ModuleMemberSchemes<'_>>,
) -> (CoreProgram, Vec<crate::diagnostics::Diagnostic>) {
    #[cfg(test)]
    LOWERINGS.with(|count| count.set(count.get() + 1));
    let mut lowerer =
        AstLowerer::new(hm_expr_types, interner, type_env, records, class_env, evidence);
    lowerer.member_schemes = member_schemes;
    if let (Some(class_env), Some(interner)) = (class_env, interner) {
        let none = HashMap::new();
        let aliases = records.map_or(&none, |records| &records.effect_aliases);
        lowerer.dicts = super::DictTable::from_class_env(class_env, aliases, interner);
    }
    lowerer.collect_ctor_field_names(program);
    lowerer.collect_local_function_names(program);
    lowerer.collect_specializations(program);
    let mut defs = Vec::new();
    let mut top_level_items = Vec::new();
    for stmt in &program.statements {
        lowerer.lower_top_level(stmt, &mut defs, &mut top_level_items);
    }
    let mut core = CoreProgram::new(defs, top_level_items);
    let is_dict = |name: Identifier| {
        interner
            .and_then(|interner| interner.try_resolve(name))
            .is_some_and(crate::types::class_env::is_dictionary_name)
    };
    resolve_program_binders(&mut core, &is_dict);
    assert!(
        validate_program_binders(&core, &is_dict),
        "Core binder resolution invariant failed after AST→Core lowering"
    );
    if lowerer.writes_types {
        lowerer.instantiate_uses(&mut core);
        if let (Some(class_env), Some(interner)) = (class_env, interner) {
            core.assocs = super::AssocTable::from_class_env(class_env, interner);
        }
    }
    core.types = lowerer.types;
    core.ctors = lowerer.ctors;
    core.dicts = lowerer.dicts;
    core.operations = lowerer.operations;
    if let (Some(class_env), Some(interner)) = (class_env, interner) {
        core.builtin_dictionaries =
            super::operators::BuiltinDictionaries::from_class_env(class_env, interner);
    }
    if let Some(records) = records {
        core.accepted_mismatches = records.accepted_mismatches.clone();
    }
    (core, lowerer.errors)
}

/// Put a definition's dictionary parameters ahead of its own, as
/// elaboration's `prepend_lam_params` would. Parameter types stay empty when
/// the definition had none, rather than becoming a list too short for the
/// parameters.
fn with_dict_params(
    mut dict_params: Vec<CoreBinder>,
    params: Vec<CoreBinder>,
    param_types: Vec<Option<super::CoreType>>,
) -> (Vec<CoreBinder>, Vec<Option<super::CoreType>>) {
    if dict_params.is_empty() {
        return (params, param_types);
    }
    let param_types = if param_types.is_empty() {
        param_types
    } else {
        let mut padded = vec![None; dict_params.len()];
        padded.extend(param_types);
        padded
    };
    dict_params.extend(params);
    (dict_params, param_types)
}

/// The schemes type inference recorded for each module member while the
/// module's scope was open: `(module, name)` to scheme, public and private.
#[derive(Clone, Copy)]
pub struct ModuleMemberSchemes<'a> {
    pub public: &'a HashMap<(Identifier, Identifier), crate::types::scheme::Scheme>,
    pub private: &'a HashMap<(Identifier, Identifier), crate::types::scheme::Scheme>,
}

/// Call-site instantiations seen for one name.
enum Seen {
    One(InferType),
    Conflicting,
}

/// Collects, for each user-written function, the instantiated type its call
/// sites give it. A self-call is kept apart: it is at the definition's own type
/// unless the function is polymorphically recursive.
struct CallSiteInstantiations<'a> {
    hm_expr_types: &'a HashMap<ExprId, InferType>,
    user_fns: &'a std::collections::HashSet<Identifier>,
    evidence: Option<&'a crate::types::evidence::EvidenceMap>,
    enclosing: Option<Identifier>,
    seen: HashMap<Identifier, Seen>,
    /// The types a function calls itself at.
    self_calls: HashMap<Identifier, Vec<InferType>>,
    /// Parameter names of each function, in declaration order.
    params: HashMap<Identifier, Vec<Identifier>>,
    /// Functions that receive dictionaries, for a declared bound or for one
    /// inference found.
    constrained: std::collections::HashSet<Identifier>,
    /// The *generalized* type of each parameter, read from an occurrence of it
    /// inside its own function's body.
    ///
    /// This is what makes the substitution computable without a `TypeEnv`: the
    /// generic side of the unification is recoverable from the body, so the
    /// specialisation happens on every lowering path rather than only the one
    /// that happens to carry a scheme table.
    param_types: HashMap<(Identifier, Identifier), InferType>,
}

impl<'ast> crate::ast::visit::Visitor<'ast> for CallSiteInstantiations<'_> {
    fn visit_stmt(&mut self, stmt: &'ast Statement) {
        if let Statement::Function { name, parameters, type_params, id, .. } = stmt {
            self.params.insert(*name, parameters.clone());
            let inferred = self
                .evidence
                .and_then(|evidence| evidence.definition(*id))
                .is_some_and(|definition| !definition.params.is_empty());
            if inferred || type_params.iter().any(|param| !param.constraints.is_empty()) {
                self.constrained.insert(*name);
            }
            let outer = self.enclosing.replace(*name);
            crate::ast::visit::walk_stmt(self, stmt);
            self.enclosing = outer;
            return;
        }
        crate::ast::visit::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'ast crate::syntax::expression::Expression) {
        use crate::syntax::expression::Expression;
        if let Expression::Call { function, arguments, .. } = expr
            && let Expression::Identifier { name, .. } = function.as_ref()
            && self.user_fns.contains(name)
        {
            let callee_ty = self.hm_expr_types.get(&function.expr_id());
            if Some(*name) == self.enclosing {
                self.self_calls.entry(*name).or_default().extend(callee_ty.cloned());
            } else if let Some(callee_ty) = callee_ty {
                match self.seen.get(name) {
                    None => {
                        self.seen.insert(*name, Seen::One(callee_ty.clone()));
                    }
                    Some(Seen::One(first)) if first != callee_ty => {
                        self.seen.insert(*name, Seen::Conflicting);
                    }
                    _ => {}
                }
            }
            // The callee is a call, not a value: only the arguments are walked.
            for argument in arguments {
                self.visit_expr(argument);
            }
            return;
        }
        // @KI-216: a function named anywhere but as a callee is a value, and a
        // value can be called at any type, so its call sites don't decide its
        // parameters' reps.
        if let Expression::Identifier { name, .. } = expr
            && self.user_fns.contains(name)
        {
            self.seen.insert(*name, Seen::Conflicting);
        }
        if let Expression::Identifier { name, .. } = expr
            && let Some(enclosing) = self.enclosing
            && self.params.get(&enclosing).is_some_and(|ps| ps.contains(name))
            && let Some(ty) = self.hm_expr_types.get(&expr.expr_id())
        {
            self.param_types.entry((enclosing, *name)).or_insert_with(|| ty.clone());
        }
        crate::ast::visit::walk_expr(self, expr);
    }
}

// ── Lowerer ───────────────────────────────────────────────────────────────────

pub(super) struct AstLowerer<'a> {
    /// HM-inferred types keyed by ExprId — used for type-directed code selection.
    pub(super) hm_expr_types: &'a HashMap<ExprId, InferType>,
    /// Counter for synthesizing fresh binding names.
    pub(super) fresh: u32,
    pub(super) next_binder_id: u32,
    /// The next type variable [`Self::fresh_type_var`] gives.
    next_type_var: crate::types::TypeVarId,
    /// The types of the binders made so far, which become the program's
    /// (proposal 0213).
    pub(super) types: super::TypeTable,
    /// The type of each binder made so far, by its id.
    pub(super) binder_types: Vec<Option<super::TypeId>>,
    /// Whether to write down the types of expressions, for the typed lint.
    pub(super) writes_types: bool,
    /// The dictionary type of each class in scope.
    pub(super) dicts: super::DictTable,
    /// The type of each effect operation performed so far.
    pub(super) operations: HashMap<(Identifier, Identifier), super::CoreType>,
    /// Optional interner for resolving source-level type annotations.
    pub(super) interner: Option<&'a crate::syntax::interner::Interner>,
    /// Optional TypeEnv for looking up function parameter types (Phase 7).
    type_env: Option<&'a crate::types::type_env::TypeEnv>,
    /// What inference recorded beside expression types (proposal 0213).
    pub(super) records: Option<&'a crate::ast::type_infer::TypeRecords>,
    /// Optional ClassEnv for compile-time class method dispatch (Phase 4 Step 5).
    pub(super) class_env: Option<&'a crate::types::class_env::ClassEnv>,
    pub(super) local_function_names: std::collections::HashSet<Identifier>,
    /// The names this unit binds to a *user-written* top-level or module-level
    /// function.
    ///
    /// A subset of [`Self::local_function_names`], excluding the functions
    /// dispatch generation synthesises — instance bodies and the panicking
    /// per-method stub, which carry `Span::default()` where a parsed
    /// declaration carries a real one. Used to keep a bare call to a name the
    /// program itself defines from being rewritten into a class-method
    /// dispatch; see KI-085.
    pub(super) user_function_names: std::collections::HashSet<Identifier>,
    /// The definitions with evidence parameters whose bodies are being
    /// lowered, innermost last. A call to one of them that raised no
    /// predicate passes it nothing, which in `Emit` mode is an internal
    /// error.
    pub(super) constrained_bodies: Vec<Identifier>,
    /// Set by [`Self::evidence_dict_params`] for the definition whose body
    /// is lowered next.
    pub(super) next_body_constrained: Option<Identifier>,
    pub(super) current_function_name: Option<Identifier>,
    current_module_name: Option<Identifier>,
    /// Each module member's own scheme, when the caller has them (KI-217).
    member_schemes: Option<ModuleMemberSchemes<'a>>,
    /// Proposal 0152: variant name → declared field names in declaration
    /// order. Used to desugar named-field constructor expressions, spread
    /// expressions, and named-field patterns into positional form.
    pub(super) ctor_field_names:
        std::collections::HashMap<crate::syntax::Identifier, Vec<crate::syntax::Identifier>>,
    /// Proposal 0152: ADT name → list of variant names. Used when
    /// desugaring dot access on multi-variant ADTs.
    pub(super) adt_variants:
        std::collections::HashMap<crate::syntax::Identifier, Vec<crate::syntax::Identifier>>,
    /// The type of each constructor the program declares (proposal 0213).
    pub(super) ctors: super::CtorTable,
    /// 0187 B1: for each generalized function whose call sites all agree on one
    /// concrete instantiation, the substitution that reaches it.
    ///
    /// Generalizing an unannotated helper replaces a concrete parameter type
    /// with a variable, and a variable has no `FluxRep` — so `IntRep` is lost
    /// and Aether must emit a `DropSpecialized` it previously proved
    /// unnecessary. The type is still known: it is recorded at the *call site*,
    /// which is why this is computed here and not in a `core/` pass, where
    /// `CoreExpr` carries no `ExprId` to look one up by.
    specializations: HashMap<Identifier, TypeSubst>,
    /// The substitution in force while lowering one specialised body.
    active_subst: Option<TypeSubst>,
    /// The solver's evidence, by the site that raised each predicate
    /// (0186 stage 5).
    ///
    /// Lowering is the last place an `ExprId` is in hand, so it is the only
    /// place this map can be read: `CoreExpr` carries no id to look a site up
    /// by. `None` on the paths that lower without a whole-program solve.
    pub(super) evidence: Option<&'a crate::types::evidence::EvidenceMap>,
    /// The binder of each dictionary parameter, by its owner and its index
    /// among the owner's evidence parameters (0.0.8 plan, step 1d).
    dict_param_binders: HashMap<(ExprId, u16), CoreBinder>,
    /// Internal errors: sites lowering found no usable evidence for.
    errors: Vec<crate::diagnostics::Diagnostic>,
}

impl<'a> AstLowerer<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        hm_expr_types: &'a HashMap<ExprId, InferType>,
        interner: Option<&'a crate::syntax::interner::Interner>,
        type_env: Option<&'a crate::types::type_env::TypeEnv>,
        records: Option<&'a crate::ast::type_infer::TypeRecords>,
        class_env: Option<&'a crate::types::class_env::ClassEnv>,
        evidence: Option<&'a crate::types::evidence::EvidenceMap>,
    ) -> Self {
        Self {
            hm_expr_types,
            fresh: 0,
            next_binder_id: 0,
            next_type_var: type_env.map_or(0, |env| env.counter),
            types: super::TypeTable::default(),
            binder_types: Vec::new(),
            writes_types: records.is_some() && evidence.is_some(),
            dicts: super::DictTable::default(),
            operations: HashMap::new(),
            interner,
            type_env,
            records,
            class_env,
            local_function_names: std::collections::HashSet::new(),
            user_function_names: std::collections::HashSet::new(),
            constrained_bodies: Vec::new(),
            next_body_constrained: None,
            current_function_name: None,
            current_module_name: None,
            member_schemes: None,
            ctor_field_names: std::collections::HashMap::new(),
            adt_variants: std::collections::HashMap::new(),
            ctors: super::CtorTable::default(),
            specializations: HashMap::new(),
            active_subst: None,
            evidence,
            dict_param_binders: HashMap::new(),
            errors: Vec::new(),
        }
    }

    fn lower_function_body_for_name(
        &mut self,
        name: Identifier,
        intrinsic: Option<CorePrimOp>,
        result_ty: Option<&super::CoreType>,
        params: &[CoreBinder],
        body: &Block,
        span: Span,
    ) -> CoreExpr {
        let previous = self.current_function_name.replace(name);
        let constrained = self.next_body_constrained.take() == Some(name);
        if constrained {
            self.constrained_bodies.push(name);
        }
        let body_expr = self.lower_function_body(intrinsic, result_ty, params, body, span);
        if constrained {
            self.constrained_bodies.pop();
        }
        self.current_function_name = previous;
        body_expr
    }

    fn collect_local_function_names(&mut self, program: &Program) {
        fn walk(
            stmts: &[Statement],
            out: &mut std::collections::HashSet<Identifier>,
            user: &mut std::collections::HashSet<Identifier>,
        ) {
            for stmt in stmts {
                match stmt {
                    Statement::Function { name, span, .. } => {
                        out.insert(*name);
                        // A generated instance body or dispatch stub is built
                        // with `Span::default()`; anything parsed from source
                        // has a real one. Type inference separates the two the
                        // same way, in `class_method_call_info`.
                        if *span != Span::default() {
                            user.insert(*name);
                        }
                    }
                    Statement::Module { body, .. } => walk(&body.statements, out, user),
                    _ => {}
                }
            }
        }
        walk(&program.statements, &mut self.local_function_names, &mut self.user_function_names);
    }

    /// 0187 B1: find every generalized function whose call sites all agree on
    /// one concrete instantiation, and record the substitution that reaches it.
    ///
    /// A generalized definition loses the concrete parameter type its single
    /// instantiation gave it, and with it the `FluxRep` that lets Aether prove
    /// a `DropSpecialized` unnecessary. The type has not gone anywhere — HM
    /// recorded it at the call site — so this reads it back and hands it to the
    /// body.
    ///
    /// Deliberately narrow, per 0187: one instantiation only. A function used
    /// at two types is left generalized, because specialising it means cloning
    /// the definition and rewriting call sites, and nothing yet needs that.
    ///
    /// **A self-call at the definition's own type does not count.** It is no
    /// second instantiation, and counting it would exclude every recursive
    /// function, which is most of what this exists to fix. A function whose
    /// signature is written out may call itself at another type, and is left
    /// generalized.
    pub(super) fn collect_specializations(&mut self, program: &Program) {
        let mut visitor = CallSiteInstantiations {
            hm_expr_types: self.hm_expr_types,
            user_fns: &self.user_function_names,
            evidence: self.evidence,
            enclosing: None,
            seen: HashMap::new(),
            self_calls: HashMap::new(),
            params: HashMap::new(),
            constrained: std::collections::HashSet::new(),
            param_types: HashMap::new(),
        };
        crate::ast::visit::Visitor::visit_program(&mut visitor, program);

        let visitor_constrained = std::mem::take(&mut visitor.constrained);
        let visitor_params = std::mem::take(&mut visitor.params);
        let self_calls = std::mem::take(&mut visitor.self_calls);
        let visitor_param_types = std::mem::take(&mut visitor.param_types);
        for (name, entry) in visitor.seen {
            let Seen::One(call_ty) = entry else { continue };
            // A function that receives dictionaries is never specialised here.
            //
            // Its body's types are what several sites consult to decide which
            // instance a class-method call means, while the dictionaries it is
            // handed are positional and fixed by its signature. Rewriting the
            // former without the latter makes the two disagree — verified: it
            // sends `result_directed_two_dictionaries.flx` to the wrong
            // instance and it prints `7` for a `String`.
            //
            // Nothing is lost by the exclusion: `passes::spec_dicts` copies such
            // a function for its types and its dictionaries together.
            if visitor_constrained.contains(&name) {
                continue;
            }
            // Only a fully concrete instantiation is worth anything: a
            // substitution mapping one variable to another buys no rep.
            if !call_ty.free_vars().is_empty() {
                continue;
            }
            let generic = self
                .type_env
                .and_then(|env| env.lookup(name))
                .map(|scheme| scheme.infer_type.clone());
            let subst = match generic {
                // A definition with nothing to quantify is already specialised.
                Some(generic) if generic.free_vars().is_empty() => continue,
                Some(generic) => crate::types::unify::unify(&generic, &call_ty).ok(),
                None => Self::subst_from_parameters(
                    name,
                    &call_ty,
                    &visitor_params,
                    &visitor_param_types,
                ),
            };
            // @KI-316: the body was lowered at `call_ty` though its self-call
            // passes something else.
            let recurses_at_its_own_type = |subst: &TypeSubst| {
                self_calls.get(&name).into_iter().flatten().all(|ty| {
                    crate::types::unify::unify(&ty.apply_type_subst(subst), &call_ty).is_ok()
                })
            };
            if let Some(subst) = subst
                && !subst.is_empty()
                && recurses_at_its_own_type(&subst)
            {
                if std::env::var("FLUX_DBG_SPEC").is_ok() {
                    let shown = self
                        .interner
                        .map(|i| i.resolve(name).to_string())
                        .unwrap_or_else(|| format!("{name:?}"));
                    eprintln!("SPEC: {shown} specialised at {call_ty}");
                }
                self.specializations.insert(name, subst);
            }
        }
    }

    /// Derive a specialisation substitution by matching each parameter's
    /// generalized type against the type the call site gives it.
    ///
    /// Used when no `TypeEnv` is available — the function's own type is not
    /// recorded anywhere keyed by name, but each parameter's is, at the
    /// occurrences inside its body. A parameter the body never mentions
    /// contributes nothing and is skipped rather than treated as a failure.
    fn subst_from_parameters(
        name: Identifier,
        call_ty: &InferType,
        params: &HashMap<Identifier, Vec<Identifier>>,
        param_types: &HashMap<(Identifier, Identifier), InferType>,
    ) -> Option<TypeSubst> {
        let InferType::Fun(call_params, _, _) = call_ty else {
            return None;
        };
        let declared = params.get(&name)?;
        if declared.len() != call_params.len() {
            return None;
        }
        let mut subst = TypeSubst::empty();
        for (param, concrete) in declared.iter().zip(call_params.iter()) {
            let Some(generic) = param_types.get(&(name, *param)) else {
                continue;
            };
            let generic = generic.apply_type_subst(&subst);
            if let Ok(step) = crate::types::unify::unify(&generic, concrete) {
                subst = subst.compose(&step);
            }
        }
        (!subst.is_empty()).then_some(subst)
    }

    /// Proposal 0152: populate `ctor_field_names` from a program's `data`
    /// declarations, and `ctors` with each constructor's type (proposal
    /// 0213). Walks both top-level and module-nested statements.
    pub(super) fn collect_ctor_field_names(&mut self, program: &Program) {
        fn walk(
            stmts: &[Statement],
            field_names: &mut std::collections::HashMap<Identifier, Vec<Identifier>>,
            adt_variants: &mut std::collections::HashMap<Identifier, Vec<Identifier>>,
            ctors: &mut super::CtorTable,
            interner: Option<&crate::syntax::interner::Interner>,
        ) {
            for stmt in stmts {
                match stmt {
                    Statement::Data { name, type_params, variants, .. } => {
                        if let Some(interner) = interner {
                            ctors.add_data(*name, type_params, variants, interner);
                        }
                        adt_variants.insert(*name, variants.iter().map(|v| v.name).collect());
                        for variant in variants {
                            if let Some(names) = variant.field_names.as_ref() {
                                field_names.insert(variant.name, names.clone());
                            }
                        }
                    }
                    Statement::Module { body, .. } => {
                        walk(&body.statements, field_names, adt_variants, ctors, interner);
                    }
                    _ => {}
                }
            }
        }
        walk(
            &program.statements,
            &mut self.ctor_field_names,
            &mut self.adt_variants,
            &mut self.ctors,
            self.interner,
        );
        if let (Some(records), Some(interner)) = (self.records, self.interner) {
            let mut imported = super::CtorTable::default();
            for stmt in &records.imported_data {
                if let Statement::Data { name, type_params, variants, .. } = stmt {
                    imported.add_data(*name, type_params, variants, interner);
                }
            }
            self.ctors.add_missing(imported);
        }
    }

    pub(super) fn bind_name(&mut self, name: crate::syntax::Identifier) -> CoreBinder {
        CoreBinder::new(self.next_binder_id(), name)
    }

    /// A new type variable, for a part of a value no type is known for.
    /// Numbered on from inference's last, so it is none of those.
    pub(super) fn fresh_type_var(&mut self) -> super::CoreType {
        let var = self.next_type_var;
        self.next_type_var += 1;
        super::CoreType::Var(var)
    }

    fn next_binder_id(&mut self) -> super::CoreBinderId {
        let id = super::CoreBinderId(self.next_binder_id);
        self.next_binder_id += 1;
        id
    }

    /// A binder of type `ty`, or an untyped one without it.
    pub(super) fn bind_name_of_type(
        &mut self,
        name: crate::syntax::Identifier,
        ty: Option<super::CoreType>,
    ) -> CoreBinder {
        let id = self.next_binder_id();
        match ty {
            Some(ty) => {
                let binder = CoreBinder::typed(id, name, self.types.intern(ty));
                self.record_binder_type(&binder);
                binder
            }
            None => CoreBinder::new(id, name),
        }
    }

    /// A nested function's parameter when inference recorded no scheme for
    /// the function. Its annotation, when it says `Int` or `Bool`, is its
    /// type.
    fn bind_annotated_param(
        &mut self,
        name: crate::syntax::Identifier,
        annotation: Option<&crate::syntax::type_expr::TypeExpr>,
    ) -> CoreBinder {
        let ty = annotation
            .and_then(|ty| self.core_type_from_type_expr(ty))
            .filter(|ty| matches!(ty, super::CoreType::Int | super::CoreType::Bool));
        self.bind_name_of_type(name, ty)
    }

    /// A binder of the type inference gave the expression `expr_id`.
    pub(super) fn bind_name_with_expr_type(
        &mut self,
        name: crate::syntax::Identifier,
        expr_id: ExprId,
    ) -> CoreBinder {
        let ty = self.expr_core_type(expr_id);
        self.bind_name_of_type(name, ty)
    }

    /// The HM type recorded for an expression, under any specialisation in
    /// force.
    ///
    /// Every type-directed lowering decision must read types through here
    /// rather than from `hm_expr_types` directly: inside a specialised body the
    /// recorded type still names the generalized variable, and the concrete
    /// type is only reached by applying the substitution.
    pub(super) fn hm_type(&self, id: ExprId) -> Option<InferType> {
        self.hm_expr_types.get(&id).map(|ty| self.under_active_subst(ty).into_owned())
    }

    /// The Core type of the expression `id`, under any specialisation in
    /// force.
    pub(super) fn expr_core_type(&self, id: ExprId) -> Option<super::CoreType> {
        self.hm_type(id).as_ref().map(super::CoreType::from_infer)
    }

    /// `ty` under the specialisation in force, if any. The types of binders
    /// and those Core records beside them both read through here, so they
    /// agree.
    fn under_active_subst<'t>(&self, ty: &'t InferType) -> std::borrow::Cow<'t, InferType> {
        match self.active_subst.as_ref() {
            Some(subst) => std::borrow::Cow::Owned(ty.apply_type_subst(subst)),
            None => std::borrow::Cow::Borrowed(ty),
        }
    }

    /// A binder of the inferred type `ty`.
    pub(super) fn bind_name_with_type(
        &mut self,
        name: crate::syntax::Identifier,
        ty: &InferType,
    ) -> CoreBinder {
        self.bind_name_of_type(name, Some(super::CoreType::from_infer(ty)))
    }

    /// Creates binders with the parameter types that inference found.
    pub(super) fn bind_lambda_params(
        &mut self,
        parameters: &[crate::syntax::Identifier],
        lambda_expr_id: crate::syntax::expression::ExprId,
    ) -> Vec<CoreBinder> {
        if let Some(fn_ty) = self.hm_type(lambda_expr_id) {
            let param_types = fn_ty.param_types();
            if param_types.len() == parameters.len() && !param_types.is_empty() {
                return parameters
                    .iter()
                    .zip(param_types)
                    .map(|(&p, ty)| self.bind_name_with_type(p, ty))
                    .collect();
            }
        }
        parameters.iter().map(|&p| self.bind_name(p)).collect()
    }

    /// Look up a function's parameter types from the TypeEnv and create
    /// typed binders. Falls back to untyped binders if TypeEnv is unavailable.
    /// The scheme of the top-level or module function being lowered: the one
    /// inference recorded for `id`, its declaration.
    ///
    /// @KI-314: not the type environment's when there is a record. That one
    /// keeps a variable the function was never generalised over, after a use
    /// has solved it.
    ///
    /// @KI-217: without a record, a module function's scheme is the one it has
    /// as a member of its module. The final type environment's binding of the
    /// bare name is whatever was bound last under that name, an exposed,
    /// prelude or top-level function's, so it is never used inside a module;
    /// without member schemes the function's parameters stay untyped.
    fn function_scheme(
        &self,
        id: ExprId,
        fn_name: crate::syntax::Identifier,
    ) -> Option<&'a crate::types::scheme::Scheme> {
        self.recorded_scheme(id).or_else(|| match self.current_module_name {
            Some(module) => self.member_schemes.and_then(|members| {
                members
                    .public
                    .get(&(module, fn_name))
                    .or_else(|| members.private.get(&(module, fn_name)))
            }),
            None => self.type_env.and_then(|env| env.lookup(fn_name)),
        })
    }

    /// The scheme inference recorded for the binding `id`. A generated one has
    /// no id of its own.
    fn recorded_scheme(&self, id: ExprId) -> Option<&'a crate::types::scheme::Scheme> {
        self.records?.binding_schemes.get(&id).filter(|_| id.is_set())
    }

    fn bind_fn_params(
        &mut self,
        id: ExprId,
        fn_name: crate::syntax::Identifier,
        parameters: &[crate::syntax::Identifier],
    ) -> Vec<CoreBinder> {
        let scheme = self.function_scheme(id, fn_name);
        self.bind_params_from_scheme(scheme, parameters)
            .unwrap_or_else(|| parameters.iter().map(|&p| self.bind_name(p)).collect())
    }

    /// Binders for `parameters` typed from `scheme`'s function type under the
    /// active substitution, or `None` when there is no scheme or its function
    /// type takes another number of parameters.
    fn bind_params_from_scheme(
        &mut self,
        scheme: Option<&crate::types::scheme::Scheme>,
        parameters: &[crate::syntax::Identifier],
    ) -> Option<Vec<CoreBinder>> {
        let fn_ty = self.under_active_subst(&scheme?.infer_type).into_owned();
        let param_types = fn_ty.param_types();
        (param_types.len() == parameters.len()).then(|| {
            parameters
                .iter()
                .zip(param_types)
                .map(|(&p, ty)| self.bind_name_with_type(p, ty))
                .collect()
        })
    }

    /// A nested function's own scheme, which inference records by the
    /// function's id (proposal 0213).
    ///
    /// @KI-295: not looked up by name, which finds whatever function of that
    /// name the final type environment bound last.
    fn nested_function_scheme(&self, id: ExprId) -> Option<&'a crate::types::scheme::Scheme> {
        self.recorded_scheme(id)
    }

    /// The binder of the top-level or module function `fn_name`, of its
    /// whole type.
    fn bind_function_name(&mut self, id: ExprId, fn_name: crate::syntax::Identifier) -> CoreBinder {
        let ty = self.full_function_core_type(id, fn_name);
        self.bind_name_of_type(fn_name, ty)
    }

    /// The binder of the nested function `id`, of its own scheme's type.
    fn bind_nested_function_name(
        &mut self,
        name: crate::syntax::Identifier,
        id: ExprId,
    ) -> CoreBinder {
        let ty = self.nested_function_scheme(id).map(|scheme| self.scheme_core_type(scheme));
        self.bind_name_of_type(name, ty)
    }

    /// Allocate a fresh synthetic `Identifier` for compiler-generated bindings.
    /// Used by future passes that need to introduce new named temporaries.
    #[allow(dead_code)]
    pub(super) fn fresh_name(
        &mut self,
        interner: &mut crate::syntax::interner::Interner,
    ) -> crate::syntax::Identifier {
        let id = self.fresh;
        self.fresh += 1;
        interner.intern(&format!("$tmp{id}"))
    }

    /// Look up the HM-inferred type for an expression, if available.
    /// Intended for type-driven passes (e.g. emitting `IAdd` vs `Add`).
    #[allow(dead_code)]
    pub(super) fn expr_type(&self, id: ExprId) -> Option<&InferType> {
        self.hm_expr_types.get(&id)
    }

    fn lambda_signature_from_infer_type(
        &self,
        ty: Option<&InferType>,
    ) -> (Vec<Option<super::CoreType>>, Option<super::CoreType>) {
        match ty.map(|ty| self.under_active_subst(ty)).as_deref() {
            Some(InferType::Fun(params, ret, _)) => (
                params.iter().map(|param| Some(super::CoreType::from_infer(param))).collect(),
                Some(super::CoreType::from_infer(ret)),
            ),
            _ => (Vec::new(), None),
        }
    }

    fn lambda_signature_from_expr_id(
        &self,
        id: ExprId,
    ) -> (Vec<Option<super::CoreType>>, Option<super::CoreType>) {
        self.lambda_signature_from_infer_type(self.hm_expr_types.get(&id))
    }

    fn function_signature(
        &self,
        id: ExprId,
        fn_name: crate::syntax::Identifier,
    ) -> (Vec<Option<super::CoreType>>, Option<super::CoreType>) {
        self.lambda_signature_from_infer_type(
            self.function_scheme(id, fn_name).map(|scheme| &scheme.infer_type),
        )
    }

    /// A nested function's signature, from its own scheme. No parameter
    /// types are recorded when they don't match the `arity` it is lowered
    /// with, as for a top-level function.
    fn nested_function_signature(
        &self,
        id: ExprId,
        arity: usize,
    ) -> (Vec<Option<super::CoreType>>, Option<super::CoreType>) {
        let (mut param_types, result_ty) = self.lambda_signature_from_infer_type(
            self.nested_function_scheme(id).map(|scheme| &scheme.infer_type),
        );
        if param_types.len() != arity {
            param_types = Vec::new();
        }
        (param_types, result_ty)
    }

    /// A top-level function's type. Nothing outside the function binds a
    /// variable its type mentions, so each one is quantified, whether or not
    /// its scheme lists it: a generated instance method's scheme leaves its
    /// dictionary parameter's out.
    fn full_function_core_type(
        &self,
        id: ExprId,
        fn_name: crate::syntax::Identifier,
    ) -> Option<super::CoreType> {
        let scheme = self.function_scheme(id, fn_name)?;
        let body = super::CoreType::from_infer(&self.under_active_subst(&scheme.infer_type));
        let vars: Vec<_> = scheme.forall.iter().copied().chain(body.free_type_vars()).collect();
        Some(super::CoreType::quantified(&vars, body))
    }

    /// `scheme`'s Core type under the specialisation in force, which leaves
    /// unquantified each variable it replaces.
    fn scheme_core_type(&self, scheme: &crate::types::scheme::Scheme) -> super::CoreType {
        let body = super::CoreType::from_infer(&self.under_active_subst(&scheme.infer_type));
        super::CoreType::quantified(&scheme.forall, body)
    }

    /// A `let`'s type: the scheme inference recorded for it by its value's
    /// id, or else its value's type.
    fn let_core_type(&self, value: ExprId) -> Option<super::CoreType> {
        match self.recorded_scheme(value) {
            Some(scheme) => Some(self.scheme_core_type(scheme)),
            None => self.expr_core_type(value),
        }
    }

    /// Convert a source-level type annotation to a `CoreType`, if the interner
    /// is available. This preserves container/tuple/function structure and
    /// keeps source-level abstract names explicit instead of dropping them.
    fn core_type_from_type_expr(
        &self,
        type_expr: &crate::syntax::type_expr::TypeExpr,
    ) -> Option<super::CoreType> {
        let interner = self.interner?;
        match type_expr {
            crate::syntax::type_expr::TypeExpr::Named { name, args, .. } => {
                let args = args
                    .iter()
                    .map(|arg| self.core_type_from_type_expr(arg))
                    .collect::<Option<Vec<_>>>()?;
                let resolved = interner.resolve(*name);
                Some(match resolved {
                    "Int" if args.is_empty() => super::CoreType::Int,
                    "Float" if args.is_empty() => super::CoreType::Float,
                    "Bool" if args.is_empty() => super::CoreType::Bool,
                    "String" if args.is_empty() => super::CoreType::String,
                    "Unit" if args.is_empty() => super::CoreType::Unit,
                    "Never" if args.is_empty() => super::CoreType::Never,
                    "List" if args.len() == 1 => super::CoreType::List(Box::new(args[0].clone())),
                    "Array" if args.len() == 1 => super::CoreType::Array(Box::new(args[0].clone())),
                    "Option" if args.len() == 1 => {
                        super::CoreType::Option(Box::new(args[0].clone()))
                    }
                    "Either" if args.len() == 2 => super::CoreType::Either(
                        Box::new(args[0].clone()),
                        Box::new(args[1].clone()),
                    ),
                    "Map" if args.len() == 2 => {
                        super::CoreType::Map(Box::new(args[0].clone()), Box::new(args[1].clone()))
                    }
                    // A type variable written in an annotation has no
                    // inference variable to stand for it here.
                    _ if resolved.chars().next().is_some_and(|ch| ch.is_lowercase()) => {
                        return None;
                    }
                    _ => super::CoreType::Adt(*name, args),
                })
            }
            // @KI-229: the annotation `()` is the unit type.
            crate::syntax::type_expr::TypeExpr::Tuple { elements, .. } if elements.is_empty() => {
                Some(super::CoreType::Unit)
            }
            crate::syntax::type_expr::TypeExpr::Tuple { elements, .. } => {
                Some(super::CoreType::Tuple(
                    elements
                        .iter()
                        .map(|elem| self.core_type_from_type_expr(elem))
                        .collect::<Option<Vec<_>>>()?,
                ))
            }
            // Effects written in an annotation are not resolved to a row here.
            crate::syntax::type_expr::TypeExpr::Function { params, ret, effects, .. }
                if effects.is_empty() =>
            {
                Some(super::CoreType::Function(
                    params
                        .iter()
                        .map(|param| self.core_type_from_type_expr(param))
                        .collect::<Option<Vec<_>>>()?,
                    super::CoreEffectRow::pure(),
                    Box::new(self.core_type_from_type_expr(ret)?),
                ))
            }
            crate::syntax::type_expr::TypeExpr::Function { .. } => None,
        }
    }

    // ── Top-level statements ─────────────────────────────────────────────────

    fn lower_function_body(
        &mut self,
        intrinsic: Option<CorePrimOp>,
        result_ty: Option<&super::CoreType>,
        params: &[CoreBinder],
        body: &Block,
        span: Span,
    ) -> CoreExpr {
        if let Some(op) = intrinsic {
            let args = params.iter().map(|param| CoreExpr::bound_var(param, span)).collect();
            // The declaration is the primitive's signature.
            self.typed(CoreExpr::PrimOp { op, args, span }, result_ty.cloned())
        } else {
            self.lower_block(body)
        }
    }

    fn lower_top_level(
        &mut self,
        stmt: &Statement,
        out: &mut Vec<CoreDef>,
        top_level_items: &mut Vec<CoreTopLevelItem>,
    ) {
        if let Some(item) = self.lower_decl_item(stmt) {
            top_level_items.push(item);
        }
        match stmt {
            // Named function definition → CoreDef wrapping a curried Lam.
            Statement::Function {
                name,
                parameters,
                body,
                fip,
                intrinsic,
                span,
                return_type,
                id,
                ..
            } => {
                // 0187 B1: lower this body under its single instantiation, if
                // it has one. Set before the parameters are bound — their reps
                // are the whole point.
                let restore_subst = self.active_subst.take();
                self.active_subst = self.specializations.get(name).cloned();
                let mut binder = self.bind_function_name(*id, *name);
                let mut params = self.bind_fn_params(*id, *name, parameters);
                let (mut param_types, inferred_result_ty) = self.function_signature(*id, *name);
                // Guard: param_types must match params length. If the scheme's
                // Fun type has a different arity (e.g., from cross-function
                // inlining or module-scoped name shadowing), discard param_types
                // to prevent LamParamTypeMismatch.
                if !param_types.is_empty() && param_types.len() != params.len() {
                    param_types = Vec::new();
                }
                // Before the body: its method calls read these binders.
                let dict_params = self.evidence_dict_params(*id, *name, &mut params, *span);
                let result_ty = inferred_result_ty.as_ref();
                let body_expr = self.lower_function_body_for_name(
                    *name, *intrinsic, result_ty, &params, body, *span,
                );
                let (params, param_types) = with_dict_params(dict_params, params, param_types);
                self.retype_function(&mut binder, &params);
                // Always wrap in Lam, even for parameterless functions — the
                // Core→IR lowerer uses the Lam marker to distinguish function
                // definitions from value bindings.  We construct Lam directly
                // instead of using CoreExpr::lambda() which elides empty params.
                let expr = CoreExpr::Lam {
                    params,
                    param_types,
                    result_ty: inferred_result_ty.clone(),
                    body: Box::new(body_expr),
                    span: *span,
                };
                let expr = self.generalised(&binder, expr);
                // For functions, build a Function CoreType from body's last expression type.
                // The function itself doesn't have a single ExprId, but the body block does.
                let mut def = CoreDef::new(binder, expr, true, *span);
                def.fip = *fip;
                // Preserve the full inferred function type for semantic/debug
                // Core dumps. Downstream lowering can peel `forall` wrappers
                // when it needs concrete parameter/return metadata.
                def.result_ty =
                    self.full_function_core_type(*id, *name).or_else(|| inferred_result_ty.clone());
                // If HM didn't resolve the result type, fall back to the
                // source return-type annotation.  This is critical for
                // recursive functions where HM may leave the return type as
                // an unresolved variable.
                if def.result_ty.is_none()
                    && let Some(rt) = return_type
                    && let Some(annotated_ty) = self.core_type_from_type_expr(rt)
                {
                    def.result_ty = Some(annotated_ty);
                }
                out.push(def);
                self.active_subst = restore_subst;
            }

            // Value binding → CoreDef for the RHS expression.
            Statement::Let { name, value, span, .. } => {
                let result_ty = self.let_core_type(value.expr_id());
                let binder = self.bind_name_of_type(*name, result_ty.clone());
                let value = self.lower_expr(value);
                let value = self.generalised(&binder, value);
                let mut def = CoreDef::new(binder, value, false, *span);
                def.result_ty = result_ty;
                out.push(def);
            }

            // Assignment (mutable rebind) → treat as a new CoreDef.
            Statement::Assign { name, value, span } => {
                let result_ty = self.expr_core_type(value.expr_id());
                let binder = self.bind_name_with_expr_type(*name, value.expr_id());
                let mut def = CoreDef::new(binder, self.lower_expr(value), false, *span);
                def.result_ty = result_ty;
                out.push(def);
            }

            // Expression statement → anonymous CoreDef (evaluated for effects).
            Statement::Expression { expression, span, .. } => {
                let result_ty = self.expr_core_type(expression.expr_id());
                let mut def = CoreDef::new_anonymous(
                    self.bind_name_with_expr_type(
                        crate::syntax::symbol::Symbol::new(0),
                        expression.expr_id(),
                    ),
                    self.lower_expr(expression),
                    false,
                    *span,
                );
                def.result_ty = result_ty;
                out.push(def);
            }

            // Destructuring let → synthetic tmp var + Case alt for the pattern.
            Statement::LetDestructure { pattern, value, span, .. } => {
                let rhs = self.lower_expr(value);
                let value_ty = self.expr_core_type(value.expr_id());
                let core_pat = self.lower_pattern_typed(pattern, value_ty.as_ref());
                // Wrap: let $destructure = value in case $destructure of { pat -> () }
                // At the top level we emit this as one def per bound variable by
                // expanding the pattern into field accesses where possible.
                self.expand_destructure_top_level(core_pat, rhs, value.expr_id(), *span, out);
            }

            // Return at top level is unusual but syntactically valid in some contexts.
            Statement::Return { value, span } => {
                if let Some(val) = value {
                    out.push(CoreDef::new_anonymous(
                        self.bind_name_with_expr_type(
                            crate::syntax::symbol::Symbol::new(0),
                            val.expr_id(),
                        ),
                        self.lower_expr(val),
                        false,
                        *span,
                    ));
                }
            }

            // Declarations that don't produce runtime values — skip.
            Statement::Module { name, body, .. } => {
                let previous_module = self.current_module_name.replace(*name);
                self.lower_module_defs(&body.statements, out);
                self.current_module_name = previous_module;
            }

            Statement::Import { .. }
            | Statement::Data { .. }
            | Statement::EffectDecl { .. }
            | Statement::EffectAlias { .. }
            | Statement::TypeAlias(_)
            | Statement::Class { .. }
            | Statement::Instance { .. } => {}
        }
    }

    fn lower_module_defs(&mut self, stmts: &[Statement], out: &mut Vec<CoreDef>) {
        for stmt in stmts {
            match stmt {
                Statement::Let { name, value, span, .. } => {
                    let result_ty = self.let_core_type(value.expr_id());
                    let binder = self.bind_name_of_type(*name, result_ty.clone());
                    let value = self.lower_expr(value);
                    let value = self.generalised(&binder, value);
                    let mut def = CoreDef::new(binder, value, false, *span);
                    def.result_ty = result_ty;
                    out.push(def);
                }
                Statement::Function { name, parameters, body, intrinsic, span, id, .. } => {
                    let mut binder = self.bind_function_name(*id, *name);
                    let mut params = self.bind_fn_params(*id, *name, parameters);
                    let (mut param_types, result_ty) = self.function_signature(*id, *name);
                    if !param_types.is_empty() && param_types.len() != params.len() {
                        param_types = Vec::new();
                    }
                    // Before the body: its method calls read these binders.
                    let dict_params = self.evidence_dict_params(*id, *name, &mut params, *span);
                    let body_expr = self.lower_function_body_for_name(
                        *name,
                        *intrinsic,
                        result_ty.as_ref(),
                        &params,
                        body,
                        *span,
                    );
                    let (params, param_types) = with_dict_params(dict_params, params, param_types);
                    self.retype_function(&mut binder, &params);
                    let expr = CoreExpr::Lam {
                        params,
                        param_types,
                        result_ty,
                        body: Box::new(body_expr),
                        span: *span,
                    };
                    let expr = self.generalised(&binder, expr);
                    let mut def = CoreDef::new(binder, expr, true, *span);
                    def.result_ty = self.full_function_core_type(*id, *name);
                    out.push(def);
                }
                Statement::Module { name, body, .. } => {
                    let previous_module = self.current_module_name.replace(*name);
                    self.lower_module_defs(&body.statements, out);
                    self.current_module_name = previous_module;
                }
                _ => {}
            }
        }
    }

    fn lower_decl_item(&mut self, stmt: &Statement) -> Option<CoreTopLevelItem> {
        match stmt {
            Statement::Let { is_public, name, span, .. } => {
                Some(CoreTopLevelItem::Let { is_public: *is_public, name: *name, span: *span })
            }
            Statement::Function {
                is_public,
                name,
                type_params,
                parameters,
                parameter_types,
                return_type,
                effects,
                body: _,
                span,
                fip: _,
                intrinsic: _,
                id: _,
            } => Some(CoreTopLevelItem::Function {
                is_public: *is_public,
                name: *name,
                type_params: Statement::function_type_param_names(type_params),
                parameters: parameters.clone(),
                parameter_types: parameter_types.clone(),
                return_type: return_type.clone(),
                effects: effects.clone(),
                span: *span,
            }),
            Statement::Module { name, body, span } => Some(CoreTopLevelItem::Module {
                name: *name,
                body: body
                    .statements
                    .iter()
                    .filter_map(|item| self.lower_decl_item(item))
                    .collect(),
                span: *span,
            }),
            Statement::Import { name, alias, except, exposing, span } => {
                Some(CoreTopLevelItem::Import {
                    name: *name,
                    alias: *alias,
                    except: except.clone(),
                    exposing: exposing.clone(),
                    span: *span,
                })
            }
            Statement::Data {
                // Proposal 0151: ADT visibility is enforced at the class
                // visibility walker; Core IR is visibility-blind.
                is_public: _,
                name,
                type_params,
                variants,
                span,
                deriving: _,
            } => Some(CoreTopLevelItem::Data {
                name: *name,
                type_params: type_params.clone(),
                variants: variants.clone(),
                span: *span,
            }),
            Statement::EffectDecl { name, ops, span } => {
                Some(CoreTopLevelItem::EffectDecl { name: *name, ops: ops.clone(), span: *span })
            }
            // Effect aliases (Proposal 0161 B1) are a compile-time-only
            // construct — they are consumed by the Compiler's alias table
            // before Core lowering runs, so the Core IR never sees them.
            Statement::EffectAlias { .. } => None,
            Statement::TypeAlias(_) => None,
            Statement::Class {
                // Proposal 0151: Core IR is currently visibility-blind. Phase
                // 2 will revisit whether `CoreTopLevelItem::Class` needs to
                // carry visibility for `.flxi` serialization; until then we
                // drop the field at the AST→Core boundary.
                is_public: _,
                name,
                type_params,
                superclasses,
                methods,
                span,
                ..
            } => Some(CoreTopLevelItem::Class {
                name: *name,
                type_params: type_params.clone(),
                superclasses: superclasses.clone(),
                methods: methods.clone(),
                span: *span,
            }),
            Statement::Instance {
                is_public: _,
                class_name,
                type_args,
                context,
                methods,
                // Type-level only: every application is reduced before Core.
                associated_types: _,
                span,
                name_span: _,
            } => Some(CoreTopLevelItem::Instance {
                class_name: *class_name,
                type_args: type_args.clone(),
                context: context.clone(),
                methods: methods.clone(),
                span: *span,
            }),
            Statement::LetDestructure { .. }
            | Statement::Return { .. }
            | Statement::Expression { .. }
            | Statement::Assign { .. } => None,
        }
    }

    // ── Block lowering ───────────────────────────────────────────────────────

    /// Lower a `Block` (sequence of statements) into a single `CoreExpr`.
    ///
    /// Each statement is desugared:
    /// - `let x = e; rest` → `Let(x, e, rest)`
    /// - `fn f(p) { b }; rest` → `LetRec(f, Lam(p, b), rest)`
    /// - `e; rest` → `Let($_, e, rest)`   (sequence — result is discarded)
    /// - last expression → the block's return value
    pub(super) fn lower_block(&mut self, block: &Block) -> CoreExpr {
        self.lower_stmts(&block.statements, block.span)
    }

    fn lower_stmts(&mut self, stmts: &[Statement], span: Span) -> CoreExpr {
        // Find where the "value" of the block comes from.
        // It's the last statement if it's a non-semicolon expression,
        // otherwise the block returns unit.
        match stmts {
            [] => CoreExpr::Lit(CoreLit::Unit, span),

            [single] => self.lower_stmt_as_expr(single, span),

            [rest @ .., last] => {
                let tail = self.lower_stmts(std::slice::from_ref(last), span);
                self.prepend_stmt(&rest[rest.len() - 1..], rest, tail, span)
            }
        }
    }

    /// Lower the full statement slice by prepending one statement at a time.
    ///
    /// Function definitions are grouped by mutual reference rather than by
    /// adjacency — see [`crate::binding_groups::plan_block`] — so a
    /// statement standing between two mutually recursive definitions no longer
    /// splits them into separate, wrongly nested bindings.
    fn prepend_stmts(&mut self, stmts: &[Statement], body: CoreExpr, span: Span) -> CoreExpr {
        let plan = crate::binding_groups::plan_block(stmts);

        // Right-to-left, so each item is prepended around the tail already built.
        let mut result = body;
        for item in plan.iter().rev() {
            result = match item {
                crate::binding_groups::PlanItem::Group { members } => match members.as_slice() {
                    [(_, single)] => self.prepend_one_stmt(single, result, span),
                    many => {
                        let stmts: Vec<&Statement> = many.iter().map(|(_, s)| *s).collect();
                        self.lower_scc_group(&stmts, result)
                    }
                },
                crate::binding_groups::PlanItem::Other(_, stmt) => {
                    self.prepend_one_stmt(stmt, result, span)
                }
            };
        }
        result
    }

    /// Lower a multi-function SCC as a `LetRecGroup`.
    fn lower_scc_group(&mut self, stmts: &[&Statement], tail: CoreExpr) -> CoreExpr {
        let span = stmts
            .first()
            .map(|s| match s {
                Statement::Function { span, .. } => *span,
                _ => Span::default(),
            })
            .unwrap_or_default();

        // Every member's name must be bound before any body is lowered: that is
        // what makes the group recursive. Binding and lowering in one pass left
        // the first member's body referring to a name the later members had not
        // introduced yet.
        let binders: Vec<_> = stmts
            .iter()
            .map(|stmt| {
                let Statement::Function { name, id, .. } = stmt else {
                    unreachable!("lower_scc_group called with non-function statement");
                };
                self.bind_nested_function_name(*name, *id)
            })
            .collect();

        let bindings: Vec<_> = stmts
            .iter()
            .zip(binders)
            .map(|(stmt, mut binder)| {
                let Statement::Function { name, parameters, body, intrinsic, span: s, id, .. } =
                    stmt
                else {
                    unreachable!("lower_scc_group called with non-function statement");
                };
                let scheme = self.nested_function_scheme(*id);
                let mut params = self
                    .bind_params_from_scheme(scheme, parameters)
                    .unwrap_or_else(|| parameters.iter().map(|&p| self.bind_name(p)).collect());
                let (param_types, result_ty) = self.nested_function_signature(*id, params.len());
                let dict_params = self.evidence_dict_params(*id, *name, &mut params, *s);
                let body_expr = self.lower_function_body_for_name(
                    *name,
                    *intrinsic,
                    result_ty.as_ref(),
                    &params,
                    body,
                    *s,
                );
                let (params, param_types) = with_dict_params(dict_params, params, param_types);
                self.retype_function(&mut binder, &params);
                let function = CoreExpr::Lam {
                    params,
                    param_types,
                    result_ty,
                    body: Box::new(body_expr),
                    span: *s,
                };
                let function = self.generalised(&binder, function);
                (binder, Box::new(function))
            })
            .collect();

        CoreExpr::LetRecGroup { bindings, body: Box::new(tail), span }
    }

    fn prepend_stmt(
        &mut self,
        _one: &[Statement],
        all_but_last: &[Statement],
        tail: CoreExpr,
        span: Span,
    ) -> CoreExpr {
        self.prepend_stmts(all_but_last, tail, span)
    }

    /// Wrap `tail` with the binding/effect introduced by a single statement.
    fn prepend_one_stmt(&mut self, stmt: &Statement, tail: CoreExpr, _span: Span) -> CoreExpr {
        match stmt {
            Statement::Let { name, value, span: s, .. } => {
                let ty = self.let_core_type(value.expr_id());
                let var = self.bind_name_of_type(*name, ty);
                let rhs = self.lower_expr(value);
                CoreExpr::Let {
                    var,
                    rhs: Box::new(self.generalised(&var, rhs)),
                    body: Box::new(tail),
                    span: *s,
                }
            }

            Statement::Function { .. } => {
                let Statement::Function {
                    name,
                    parameters,
                    parameter_types,
                    body,
                    intrinsic,
                    span: s,
                    id,
                    ..
                } = stmt
                else {
                    unreachable!();
                };
                let mut binder = self.bind_nested_function_name(*name, *id);
                let scheme = self.nested_function_scheme(*id);
                let mut params =
                    self.bind_params_from_scheme(scheme, parameters).unwrap_or_else(|| {
                        parameters
                            .iter()
                            .enumerate()
                            .map(|(i, &p)| {
                                self.bind_annotated_param(
                                    p,
                                    parameter_types.get(i).and_then(Option::as_ref),
                                )
                            })
                            .collect()
                    });
                let (param_types, result_ty) = self.nested_function_signature(*id, params.len());
                let dict_params = self.evidence_dict_params(*id, *name, &mut params, *s);
                let body_expr = self.lower_function_body_for_name(
                    *name,
                    *intrinsic,
                    result_ty.as_ref(),
                    &params,
                    body,
                    *s,
                );
                let (params, param_types) = with_dict_params(dict_params, params, param_types);
                self.retype_function(&mut binder, &params);
                let function = CoreExpr::Lam {
                    params,
                    param_types,
                    result_ty,
                    body: Box::new(body_expr),
                    span: *s,
                };
                CoreExpr::LetRec {
                    var: binder,
                    rhs: Box::new(self.generalised(&binder, function)),
                    body: Box::new(tail),
                    span: *s,
                }
            }

            Statement::Assign { name, value, span: s } => CoreExpr::Let {
                var: self.bind_name_with_expr_type(*name, value.expr_id()),
                rhs: Box::new(self.lower_expr(value)),
                body: Box::new(tail),
                span: *s,
            },

            Statement::LetDestructure { pattern, value, span: s, .. } => {
                // Bind the scrutinee to a tmp var and use Case to extract fields.
                let rhs = self.lower_expr(value);
                let value_ty = self.expr_core_type(value.expr_id());
                let core_pat = self.lower_pattern_typed(pattern, value_ty.as_ref());
                // Build: Let($tmp, rhs, Case($tmp, [core_pat → tail]))
                // We use a special sentinel name for the tmp var.
                let tmp_name = crate::syntax::symbol::Symbol::new(self.fresh + 1_000_000);
                self.fresh += 1;
                let tmp_binder = self.bind_name_with_expr_type(tmp_name, value.expr_id());
                let tmp_var = CoreExpr::bound_var(&tmp_binder, *s);
                let alt = CoreAlt { pat: core_pat, guard: None, rhs: tail, span: *s };
                CoreExpr::Let {
                    var: tmp_binder,
                    rhs: Box::new(rhs),
                    body: Box::new(CoreExpr::Case {
                        scrutinee: Box::new(tmp_var),
                        alts: vec![alt],
                        join_ty: None,
                        span: *s,
                    }),
                    span: *s,
                }
            }

            // An expression that isn't the last is evaluated for its effect,
            // with or without a semicolon.
            Statement::Expression { expression, span: s, .. } => {
                self.discard_value(expression, tail, *s)
            }

            Statement::Return { value, span: s } => {
                let ret_value = match value {
                    Some(v) => self.lower_expr(v),
                    None => CoreExpr::Lit(CoreLit::Unit, *s),
                };
                CoreExpr::Return { value: Box::new(ret_value), span: *s }
            }

            // Declarations don't contribute to block value.
            Statement::Import { .. }
            | Statement::Data { .. }
            | Statement::EffectDecl { .. }
            | Statement::EffectAlias { .. }
            | Statement::TypeAlias(_)
            | Statement::Module { .. }
            | Statement::Class { .. }
            | Statement::Instance { .. } => tail,
        }
    }

    /// `rest` after evaluating `expression` for its effect.
    fn discard_value(&mut self, expression: &Expression, rest: CoreExpr, span: Span) -> CoreExpr {
        let name = crate::syntax::symbol::Symbol::new(self.fresh + 2_000_000);
        self.fresh += 1;
        let ty = self.expr_core_type(expression.expr_id());
        CoreExpr::Let {
            var: self.bind_name_of_type(name, ty),
            rhs: Box::new(self.lower_expr(expression)),
            body: Box::new(rest),
            span,
        }
    }

    /// Lower the last (or only) statement in a block as an expression.
    fn lower_stmt_as_expr(&mut self, stmt: &Statement, span: Span) -> CoreExpr {
        match stmt {
            Statement::Expression { expression, has_semicolon: false, .. } => {
                self.lower_expr(expression)
            }
            // Semicolon-terminated expression discards its value — evaluate
            // for effect, then return unit.
            Statement::Expression { expression, has_semicolon: true, span: s } => {
                self.discard_value(expression, CoreExpr::Lit(CoreLit::Unit, *s), *s)
            }
            Statement::Return { value, span: s } => match value {
                Some(v) => CoreExpr::Return { value: Box::new(self.lower_expr(v)), span: *s },
                None => {
                    CoreExpr::Return { value: Box::new(CoreExpr::Lit(CoreLit::Unit, *s)), span: *s }
                }
            },
            // A `let` or `fn` as the last statement returns unit.
            other => {
                let unit = CoreExpr::Lit(CoreLit::Unit, span);
                self.prepend_one_stmt(other, unit, span)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ast::type_infer::{InferProgramConfig, infer_program},
        core::{CoreExpr, CorePrimOp},
        syntax::{interner::Interner, lexer::Lexer, parser::Parser},
    };

    fn parse_and_infer(
        src: &str,
    ) -> (crate::syntax::program::Program, HashMap<ExprId, InferType>, Interner) {
        let mut parser = Parser::new(Lexer::new(src));
        let program = parser.parse_program();
        let mut interner = parser.take_interner();
        let flow_sym = interner.intern("Flow");
        let hm = infer_program(
            &program,
            &interner,
            InferProgramConfig {
                file_path: None,

                preloaded_base_schemes: HashMap::new(),
                preloaded_module_member_schemes: HashMap::new(),
                task_module_bindings: std::collections::HashSet::new(),
                task_spawn_exposed: false,
                known_flow_names: std::collections::HashSet::new(),
                flow_module_symbol: flow_sym,
                preloaded_effect_op_signatures: HashMap::new(),
                effect_row_aliases: HashMap::new(),
                class_env: None,
                preloaded_adt_data: Vec::new(),
                private_types: Default::default(),
            },
        );
        let types = hm.expr_types;
        (program, types, interner)
    }

    fn parse_and_infer_full(
        src: &str,
    ) -> (crate::syntax::program::Program, crate::ast::type_infer::InferProgramResult, Interner)
    {
        let mut parser = Parser::new(Lexer::new(src));
        let program = parser.parse_program();
        let mut interner = parser.take_interner();
        let flow_sym = interner.intern("Flow");
        let hm = infer_program(
            &program,
            &interner,
            InferProgramConfig {
                file_path: None,
                preloaded_base_schemes: HashMap::new(),
                preloaded_module_member_schemes: HashMap::new(),
                task_module_bindings: std::collections::HashSet::new(),
                task_spawn_exposed: false,
                known_flow_names: std::collections::HashSet::new(),
                flow_module_symbol: flow_sym,
                preloaded_effect_op_signatures: HashMap::new(),
                effect_row_aliases: HashMap::new(),
                class_env: None,
                preloaded_adt_data: Vec::new(),
                private_types: Default::default(),
            },
        );
        (program, hm, interner)
    }

    fn collect_primops(
        program: &crate::syntax::program::Program,
        types: &HashMap<ExprId, InferType>,
    ) -> Vec<CorePrimOp> {
        let core = lower_program_ast(program, types);
        let mut ops = Vec::new();
        for def in &core.defs {
            collect_ops_in_expr(&def.expr, &mut ops);
        }
        ops
    }

    fn collect_ops_in_expr(expr: &CoreExpr, out: &mut Vec<CorePrimOp>) {
        match expr {
            CoreExpr::PrimOp { op, args, .. } => {
                out.push(*op);
                for a in args {
                    collect_ops_in_expr(a, out);
                }
            }
            CoreExpr::Lam { body, .. } => collect_ops_in_expr(body, out),
            CoreExpr::App { func, args, .. } => {
                collect_ops_in_expr(func, out);
                for a in args {
                    collect_ops_in_expr(a, out);
                }
            }
            CoreExpr::Return { value, .. } => collect_ops_in_expr(value, out),
            CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
                collect_ops_in_expr(rhs, out);
                collect_ops_in_expr(body, out);
            }
            CoreExpr::LetRecGroup { bindings, body, .. } => {
                for (_, rhs) in bindings {
                    collect_ops_in_expr(rhs, out);
                }
                collect_ops_in_expr(body, out);
            }
            CoreExpr::Case { scrutinee, alts, .. } => {
                collect_ops_in_expr(scrutinee, out);
                for alt in alts {
                    collect_ops_in_expr(&alt.rhs, out);
                }
            }
            _ => {}
        }
    }

    fn collect_var_refs<'a>(expr: &'a CoreExpr, out: &mut Vec<&'a crate::core::CoreVarRef>) {
        match expr {
            CoreExpr::Var { var, .. } => out.push(var),
            CoreExpr::Lam { body, .. } => collect_var_refs(body, out),
            CoreExpr::App { func, args, .. } => {
                collect_var_refs(func, out);
                for arg in args {
                    collect_var_refs(arg, out);
                }
            }
            CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
                collect_var_refs(rhs, out);
                collect_var_refs(body, out);
            }
            CoreExpr::LetRecGroup { bindings, body, .. } => {
                for (_, rhs) in bindings {
                    collect_var_refs(rhs, out);
                }
                collect_var_refs(body, out);
            }
            CoreExpr::Case { scrutinee, alts, .. } => {
                collect_var_refs(scrutinee, out);
                for alt in alts {
                    if let Some(guard) = &alt.guard {
                        collect_var_refs(guard, out);
                    }
                    collect_var_refs(&alt.rhs, out);
                }
            }
            CoreExpr::Con { fields, .. } => {
                for field in fields {
                    collect_var_refs(field, out);
                }
            }
            CoreExpr::Return { value, .. }
            | CoreExpr::TyLam { expr: value, .. }
            | CoreExpr::TyApp { expr: value, .. }
            | CoreExpr::Typed { expr: value, .. } => collect_var_refs(value, out),
            CoreExpr::PrimOp { args, .. } | CoreExpr::Perform { args, .. } => {
                for arg in args {
                    collect_var_refs(arg, out);
                }
            }
            CoreExpr::Handle { body, parameter, handlers, .. } => {
                if let Some(parameter) = parameter {
                    collect_var_refs(parameter, out);
                }
                collect_var_refs(body, out);
                for handler in handlers {
                    collect_var_refs(&handler.body, out);
                }
            }
            CoreExpr::Lit(_, _) => {}
            CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
                collect_var_refs(object, out);
            }
        }
    }

    #[test]
    fn integer_add_emits_iadd() {
        let src = "fn add(x: Int, y: Int) -> Int { x + y }";
        let (prog, types, _) = parse_and_infer(src);
        let ops = collect_primops(&prog, &types);
        assert!(ops.contains(&CorePrimOp::IAdd), "expected IAdd for Int addition, got: {:?}", ops);
        assert!(
            !ops.contains(&CorePrimOp::Add),
            "should not emit generic Add for typed Int addition"
        );
    }

    #[test]
    fn integer_mul_emits_imul() {
        let src = "fn mul(x: Int, y: Int) -> Int { x * y }";
        let (prog, types, _) = parse_and_infer(src);
        let ops = collect_primops(&prog, &types);
        assert!(ops.contains(&CorePrimOp::IMul), "expected IMul, got: {:?}", ops);
    }

    #[test]
    fn float_add_emits_fadd() {
        let src = "fn fadd(x: Float, y: Float) -> Float { x + y }";
        let (prog, types, _) = parse_and_infer(src);
        let ops = collect_primops(&prog, &types);
        assert!(ops.contains(&CorePrimOp::FAdd), "expected FAdd, got: {:?}", ops);
    }

    #[test]
    fn generic_add_stays_generic_without_type_info() {
        // Unannotated polymorphic add — HM resolves to Int here, so we get IAdd.
        // This test verifies that untyped additions stay as generic Add.
        // We use a String + String expression so HM infers String, not Int/Float,
        // which means no typed variant should be emitted — just generic Add.
        let src = r#"fn cat(a: String, b: String) -> String { a + b }"#;
        let (prog, types, _) = parse_and_infer(src);
        let ops = collect_primops(&prog, &types);
        // String + String should emit generic Add (no IAdd/FAdd)
        assert!(
            ops.contains(&CorePrimOp::Add),
            "expected generic Add for String addition, got: {:?}",
            ops
        );
        assert!(!ops.contains(&CorePrimOp::IAdd), "should not emit IAdd for String addition");
        assert!(!ops.contains(&CorePrimOp::FAdd), "should not emit FAdd for String addition");
    }

    #[test]
    fn lower_ast_resolves_shadowed_let_to_inner_binder() {
        let src = r#"
fn main() {
    let x = 1;
    let x = 2;
    x
}
"#;
        let (prog, types, mut interner) = parse_and_infer(src);
        let main_name = interner.intern("main");
        let core = lower_program_ast(&prog, &types);
        let main = core.defs.iter().find(|def| def.name == main_name).unwrap();
        let mut refs = Vec::new();
        collect_var_refs(&main.expr, &mut refs);
        let x_refs: Vec<_> =
            refs.into_iter().filter(|var| interner.try_resolve(var.name) == Some("x")).collect();
        let last = x_refs.last().unwrap();
        assert!(last.binder.is_some(), "expected lexical x reference to be resolved");
    }

    /// KI-216: `twice` is called directly at Int but also passed as a value,
    /// so Strings reach it too. Specialising it to its one direct call gave
    /// its parameter `IntRep`, and Aether then stored a String twice without
    /// counting it again.
    #[test]
    fn a_function_also_used_as_a_value_is_not_specialised_ki216() {
        let src = r#"
fn apply(f, v) { f(v) }
fn twice(x) { (x, x) }
fn main() {
    let a = twice(1)
    apply(twice, "s")
}
"#;
        let mut parser = Parser::new(Lexer::new(src));
        let prog = parser.parse_program();
        let mut interner = parser.take_interner();
        let flow_sym = interner.intern("Flow");
        let hm = infer_program(
            &prog,
            &interner,
            InferProgramConfig {
                file_path: None,
                preloaded_base_schemes: HashMap::new(),
                preloaded_module_member_schemes: HashMap::new(),
                task_module_bindings: std::collections::HashSet::new(),
                task_spawn_exposed: false,
                known_flow_names: std::collections::HashSet::new(),
                flow_module_symbol: flow_sym,
                preloaded_effect_op_signatures: HashMap::new(),
                effect_row_aliases: HashMap::new(),
                class_env: None,
                preloaded_adt_data: Vec::new(),
                private_types: Default::default(),
            },
        );
        let twice = interner.intern("twice");
        // With the type environment, as the compiler lowers: the parameter
        // reps come from each function's scheme under its specialisation.
        let core =
            lower_program_ast_full(&prog, &hm.expr_types, Some(&interner), Some(&hm.type_env));
        let def = core.defs.iter().find(|def| def.name == twice).expect("twice");
        let CoreExpr::Lam { params, .. } = &def.expr else {
            panic!("twice is not a lambda: {:?}", def.expr);
        };
        assert_ne!(type_of(&core, &params[0]), Some(&crate::core::CoreType::Int));
    }

    /// A function with one instantiation is lowered under it (0187 B1), so
    /// its parameters are Int. Its recorded signature must say Int too, not
    /// the scheme's variable, or the two disagree.
    #[test]
    fn a_specialised_function_records_its_instantiations_types() {
        let src = r#"
fn pick(a, b) { a }
fn main() {
    pick(1, 2)
}
"#;
        let (prog, hm, mut interner) = parse_and_infer_full(src);
        let pick = interner.intern("pick");
        let core =
            lower_program_ast_full(&prog, &hm.expr_types, Some(&interner), Some(&hm.type_env));
        let def = core.defs.iter().find(|def| def.name == pick).expect("pick");
        let CoreExpr::Lam { params, param_types, result_ty, .. } = &def.expr else {
            panic!("pick is not a lambda: {:?}", def.expr);
        };
        assert_eq!(type_of(&core, &params[0]), Some(&crate::core::CoreType::Int));
        assert_eq!(param_types[0], Some(crate::core::CoreType::Int));
        assert_eq!(result_ty.as_ref(), Some(&crate::core::CoreType::Int));
    }

    /// The types recorded inside a specialised body are the instantiation's
    /// too: a `match`'s result and a handler's state, not only the parameters.
    #[test]
    fn a_specialised_body_records_its_instantiations_types() {
        let src = r#"
effect Counter {
    next : () -> Int
}
fn pick(c, a, b) { if c { a } else { b } }
fn keep(n) {
    perform Counter.next() handle Counter(n) {
        next(resume, state) -> resume(1, state)
    }
}
fn main() {
    pick(true, 1, 2) + keep(3)
}
"#;
        let (prog, hm, mut interner) = parse_and_infer_full(src);
        let [pick, keep] = ["pick", "keep"].map(|name| interner.intern(name));
        let core =
            lower_program_ast_full(&prog, &hm.expr_types, Some(&interner), Some(&hm.type_env));
        let def = |name| core.defs.iter().find(|def| def.name == name).expect("defined");
        let CoreExpr::Lam { body, .. } = &def(pick).expr else {
            panic!("pick is not a lambda: {:?}", def(pick).expr);
        };
        let CoreExpr::Case { join_ty, .. } = body.as_ref() else {
            panic!("pick's body is not a case: {body:?}");
        };
        assert_eq!(join_ty.as_ref(), Some(&crate::core::CoreType::Int));
        let handler = find_handler(&def(keep).expr).expect("the Counter handler");
        assert_eq!(handler.state_ty, Some(crate::core::CoreType::Int));
    }

    /// Lowering says how nothing is held: explicit boxing works that out from
    /// each binder's type, and misses none.
    #[test]
    fn binders_get_their_representations_from_explicit_boxing() {
        use crate::aether::explicit_boxing::reps::binders_mut;
        use crate::core::passes::lint::{CoreLintErrorKind, LintFlags, lint_core_program};
        let src = r#"
effect Counter {
    next : () -> Int
}
fn keep(n: Int) -> Int {
    fn twice(x: Int) -> Int { x * 2 }
    perform Counter.next() handle Counter(n) {
        next(resume, state) -> resume(twice(state), state + 1)
    }
}
fn main() {
    let f = \y -> match y { Some(z) -> z + 0.5, _ -> 1.5 }
    print(keep(3))
    print(f(Some(2.0)))
}
"#;
        let (prog, hm, interner) = parse_and_infer_full(src);
        let core = lower_inferred(&prog, &hm, &interner).erased();
        let missing = |core| match lint_core_program(core, LintFlags::AFTER_BOXING) {
            Ok(()) => 0,
            Err(errors) => {
                errors.iter().filter(|e| e.kind == CoreLintErrorKind::MissingRep).count()
            }
        };
        let mut binders = core.defs.len();
        for def in &mut core.clone().defs {
            binders_mut(&mut def.expr, &mut |_| binders += 1);
        }
        assert!(binders > core.defs.len());
        assert_eq!(missing(&core), binders);

        let boxed = crate::aether::core_with_borrow_signatures(
            &core,
            &interner,
            Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .expect("boxes");
        assert_eq!(missing(&boxed), 0);
    }

    /// A parameterised handler's state has the handler parameter's type.
    #[test]
    fn a_handlers_state_binder_has_its_parameters_type() {
        let src = r#"
effect Counter {
    next : () -> Int
}

fn compute() -> Int with Counter {
    perform Counter.next()
}

fn main() -> Int {
    compute() handle Counter(0) {
        next(resume, state) -> resume(state, state + 1)
    }
}
"#;
        let (prog, hm, interner) = parse_and_infer_full(src);
        let core =
            lower_program_ast_full(&prog, &hm.expr_types, Some(&interner), Some(&hm.type_env));
        let handler =
            core.defs.iter().find_map(|def| find_handler(&def.expr)).expect("the Counter handler");
        assert_eq!(handler.state_ty, Some(crate::core::CoreType::Int));
        let state = handler.state.expect("a state binder");
        assert_eq!(type_of(&core, &state), Some(&crate::core::CoreType::Int));
    }

    /// A nested function's scheme is looked up by its bare name, which here
    /// finds the top-level `helper(x: Int)`. Its parameter must not be
    /// recorded as an Int: it is a String.
    #[test]
    fn a_nested_function_does_not_take_a_shadowed_functions_parameter_types() {
        let src = r#"
fn helper(x: Int) -> Int { x }
fn outer() -> String {
    fn helper(s: String) -> String { s + "!" }
    helper("hi")
}
fn main() {
    print(outer())
    print(helper(1))
}
"#;
        let (prog, hm, mut interner) = parse_and_infer_full(src);
        let outer = interner.intern("outer");
        let core =
            lower_program_ast_full(&prog, &hm.expr_types, Some(&interner), Some(&hm.type_env));
        let def = core.defs.iter().find(|def| def.name == outer).expect("outer");
        let nested = find_nested_lam(&def.expr).expect("the nested helper");
        let CoreExpr::Lam { params, param_types, .. } = nested else { unreachable!() };
        for (param, ty) in params.iter().zip(param_types) {
            assert_ne!(ty.as_ref(), Some(&crate::core::CoreType::Int), "{param:?}");
        }
    }

    /// The first lambda bound by a `letrec` inside `expr`.
    fn find_nested_lam(expr: &CoreExpr) -> Option<&CoreExpr> {
        match expr {
            CoreExpr::LetRec { rhs, .. } if matches!(rhs.as_ref(), CoreExpr::Lam { .. }) => {
                Some(rhs)
            }
            CoreExpr::Lam { body, .. } => find_nested_lam(body),
            CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
                find_nested_lam(rhs).or_else(|| find_nested_lam(body))
            }
            _ => None,
        }
    }

    fn type_of<'a>(
        core: &'a crate::core::CoreProgram,
        binder: &crate::core::CoreBinder,
    ) -> Option<&'a crate::core::CoreType> {
        binder.ty.map(|ty| core.types.get(ty))
    }

    fn find_handler(expr: &CoreExpr) -> Option<crate::core::CoreHandler> {
        match expr {
            CoreExpr::Handle { handlers, .. } => handlers.first().cloned(),
            CoreExpr::Lam { body, .. } => find_handler(body),
            CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
                find_handler(rhs).or_else(|| find_handler(body))
            }
            _ => None,
        }
    }

    /// Lowers `prog` with everything inference gave it, as the compiler does.
    fn lower_inferred(
        prog: &crate::syntax::program::Program,
        hm: &crate::ast::type_infer::InferProgramResult,
        interner: &Interner,
    ) -> CoreProgram {
        lower_program_ast_complete(
            prog,
            &hm.expr_types,
            Some(interner),
            Some(&hm.type_env),
            Some(&hm.records),
        )
    }

    /// The right-hand side of the first `letrec` binding `name` in `expr`.
    fn find_letrec(expr: &CoreExpr, name: crate::syntax::Identifier) -> Option<&CoreExpr> {
        match expr {
            CoreExpr::LetRec { var, rhs, .. } if var.name == name => Some(rhs),
            CoreExpr::Lam { body, .. } => find_letrec(body, name),
            CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
                find_letrec(rhs, name).or_else(|| find_letrec(body, name))
            }
            _ => None,
        }
    }

    /// KI-295: a nested function's scheme was looked up by its bare name in
    /// the final type environment, which finds the top-level `helper(x: Int)`
    /// bound last, so the nested `helper` recorded an Int result and no
    /// parameter types. It takes Strings and returns one.
    #[test]
    fn a_nested_function_records_its_own_types_not_a_same_named_ones_ki295() {
        let src = r#"
fn helper(x: Int) -> Int { x }

fn outer() -> String {
    fn helper(s: String) -> String { s + "!" }
    helper("hi")
}
"#;
        let (prog, hm, mut interner) = parse_and_infer_full(src);
        let (outer, helper) = (interner.intern("outer"), interner.intern("helper"));
        let core = lower_inferred(&prog, &hm, &interner);
        let def = core.defs.iter().find(|def| def.name == outer).expect("outer");
        let Some(CoreExpr::Lam { params, param_types, result_ty, .. }) =
            find_letrec(&def.expr, helper)
        else {
            panic!("the nested helper is not a letrec lambda: {:?}", def.expr);
        };
        assert_eq!(param_types, &[Some(crate::core::CoreType::String)]);
        assert_eq!(result_ty.as_ref(), Some(&crate::core::CoreType::String));
        assert_eq!(type_of(&core, &params[0]), Some(&crate::core::CoreType::String));
    }

    /// The value of an `if` with no `else` is `()` when the condition is false,
    /// even if its branch returns an Int (KI-305). The temporary that discards
    /// such a value must not promise an Int, whatever encloses the `if`.
    #[test]
    fn a_discarded_if_without_an_else_does_not_have_its_branch_s_type_ki305() {
        let src = r#"
fn returns(n: Int) -> Int {
    if n < 2 { return n; }
    n
}

fn nested(n: Int) -> Int {
    if n < 2 { if n < 1 { return n; } } else { n; };
    n
}

fn matched(n: Int) -> Int {
    match n { 0 -> if n < 1 { n; }, _ -> if n < 2 { return n; } };
    n
}

fn whole(n: Int) -> Int {
    if n < 2 { n } else { 3 };
    n
}
"#;
        let (prog, hm, mut interner) = parse_and_infer_full(src);
        let core = lower_inferred(&prog, &hm, &interner);
        let mut discarded = |name: &str| {
            let name = interner.intern(name);
            let def = core.defs.iter().find(|def| def.name == name).expect("the function");
            let CoreExpr::Lam { body, .. } = &def.expr else {
                panic!("not a lambda: {:?}", def.expr);
            };
            let CoreExpr::Let { var, .. } = body.as_ref() else {
                panic!("does not discard a value first: {body:?}");
            };
            core.types.get(var.ty.expect("a type")).clone()
        };
        for name in ["returns", "nested", "matched"] {
            assert_eq!(discarded(name), crate::core::CoreType::Unit, "{name}");
        }
        assert_eq!(discarded("whole"), crate::core::CoreType::Int);
    }

    /// A list pattern's tail took the scrutinee's type whatever that was, so
    /// matching `None` against `[h | t]`, which inference accepts, recorded
    /// `t` as an Option. A tail is a list whatever the scrutinee is.
    #[test]
    fn a_list_patterns_tail_does_not_take_a_type_that_is_not_a_list() {
        let src = r#"
fn main() -> Int {
    match None {
        [h | t] -> 1,
        _ -> 0,
    }
}
"#;
        let (prog, hm, interner) = parse_and_infer_full(src);
        let core = lower_inferred(&prog, &hm, &interner);
        let CoreExpr::Lam { body, .. } = &core.defs[0].expr else {
            panic!("main is not a lambda: {:?}", core.defs[0].expr);
        };
        let CoreExpr::Case { alts, .. } = body.as_ref() else {
            panic!("main's body is not a case: {body:?}");
        };
        let crate::core::CorePat::Con { fields, .. } = &alts[0].pat else {
            panic!("not a constructor pattern: {:?}", alts[0].pat);
        };
        let crate::core::CorePat::Var(tail) = &fields[1] else {
            panic!("the tail is not a variable: {:?}", fields[1]);
        };
        let ty = tail.ty.map(|ty| core.types.get(ty));
        assert!(matches!(ty, Some(crate::core::CoreType::List(_))), "{ty:?}");
    }

    /// KI-217: a module function's parameters came from a bare-name lookup
    /// in the final type environment, which returns the last binding of that
    /// name, here the top-level `size(x: Int)`. `M.size` takes Strings.
    #[test]
    fn a_module_function_takes_its_own_scheme_not_a_same_named_one_ki217() {
        let src = r#"
module M {
    public fn size(x) { (x, x) }
}
fn size(n: Int) -> Int { n }
fn main() {
    M.size("s")
}
"#;
        let (prog, hm, mut interner) = parse_and_infer_full(src);
        let size = interner.intern("size");
        let core =
            lower_program_ast_full(&prog, &hm.expr_types, Some(&interner), Some(&hm.type_env));
        let pair = core
            .defs
            .iter()
            .filter(|def| def.name == size)
            .find_map(|def| match &def.expr {
                CoreExpr::Lam { params, body, .. }
                    if matches!(
                        body.as_ref(),
                        CoreExpr::PrimOp { op: CorePrimOp::MakeTuple, .. }
                    ) =>
                {
                    Some(params[0])
                }
                _ => None,
            })
            .expect("M.size");
        assert_ne!(type_of(&core, &pair), Some(&crate::core::CoreType::Int));
    }

    #[test]
    fn lower_ast_leaves_external_name_unbound() {
        let src = r#"
fn main() {
    print("ok")
}
"#;
        let (prog, types, mut interner) = parse_and_infer(src);
        let main_name = interner.intern("main");
        let core = lower_program_ast(&prog, &types);
        let main = core.defs.iter().find(|def| def.name == main_name).unwrap();
        let mut refs = Vec::new();
        collect_var_refs(&main.expr, &mut refs);
        let print_ref = refs
            .into_iter()
            .find(|var| interner.try_resolve(var.name) == Some("print"))
            .expect("expected print reference");
        assert_eq!(print_ref.binder, None, "external name should stay unresolved in Core");
    }

    #[test]
    fn lower_ast_preserves_module_data_and_effect_declarations() {
        let src = r#"
module Demo {
    fn value() { 1 }
}

data MaybeInt {
    SomeInt(Int)
    NoneInt
}

effect Console {
    print: String -> Unit
}
"#;
        let (prog, types, _) = parse_and_infer(src);
        let core = lower_program_ast(&prog, &types);

        assert!(matches!(core.top_level_items.first(), Some(CoreTopLevelItem::Module { .. })));
        assert!(matches!(core.top_level_items.get(1), Some(CoreTopLevelItem::Data { .. })));
        assert!(matches!(core.top_level_items.get(2), Some(CoreTopLevelItem::EffectDecl { .. })));

        let module_body = match &core.top_level_items[0] {
            CoreTopLevelItem::Module { body, .. } => body,
            other => panic!("expected module item, got {other:?}"),
        };
        assert!(matches!(module_body.first(), Some(CoreTopLevelItem::Function { .. })));
    }

    #[test]
    fn lower_ast_does_not_drop_symbol_zero_named_global_bindings() {
        let src = r#"
let f = len
f("flux")
"#;
        let (prog, types, mut interner) = parse_and_infer(src);
        let f_name = interner.intern("f");
        assert_eq!(f_name.as_u32(), 0, "test requires first identifier to be Symbol(0)");

        let core = lower_program_ast(&prog, &types);
        let f_def = core
            .defs
            .iter()
            .find(|def| def.name == f_name && !def.is_anonymous())
            .expect("expected named top-level def for f");
        let anon_def = core
            .defs
            .iter()
            .find(|def| def.is_anonymous())
            .expect("expected anonymous top-level expression def");

        let mut refs = Vec::new();
        collect_var_refs(&anon_def.expr, &mut refs);
        let f_ref = refs
            .into_iter()
            .find(|var| var.name == f_name)
            .expect("expected call through top-level f binding");
        assert_eq!(
            f_ref.binder,
            Some(f_def.binder.id),
            "top-level Symbol(0) binding should still resolve lexically"
        );
    }

    // ── SCC integration tests (full lowering) ─────────────────────────

    /// Count LetRecGroup nodes and individual LetRec nodes in the body
    /// of the main function's Core IR.
    fn count_binding_kinds(src: &str) -> (usize, usize) {
        let (program, types, _interner) = parse_and_infer(src);
        let core = lower_program_ast(&program, &types);
        let main_def = core.defs.iter().find(|d| !d.is_anonymous()).unwrap();
        let mut groups = 0;
        let mut singles = 0;
        count_bindings_in_expr(&main_def.expr, &mut groups, &mut singles);
        (groups, singles)
    }

    fn count_bindings_in_expr(expr: &CoreExpr, groups: &mut usize, singles: &mut usize) {
        match expr {
            CoreExpr::LetRecGroup { bindings, body, .. } => {
                *groups += 1;
                for (_, rhs) in bindings {
                    count_bindings_in_expr(rhs, groups, singles);
                }
                count_bindings_in_expr(body, groups, singles);
            }
            CoreExpr::LetRec { rhs, body, .. } => {
                *singles += 1;
                count_bindings_in_expr(rhs, groups, singles);
                count_bindings_in_expr(body, groups, singles);
            }
            CoreExpr::Let { rhs, body, .. } => {
                count_bindings_in_expr(rhs, groups, singles);
                count_bindings_in_expr(body, groups, singles);
            }
            CoreExpr::Lam { body, .. } => count_bindings_in_expr(body, groups, singles),
            CoreExpr::Case { scrutinee, alts, .. } => {
                count_bindings_in_expr(scrutinee, groups, singles);
                for alt in alts {
                    count_bindings_in_expr(&alt.rhs, groups, singles);
                }
            }
            CoreExpr::App { func, args, .. } => {
                count_bindings_in_expr(func, groups, singles);
                for a in args {
                    count_bindings_in_expr(a, groups, singles);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn scc_chain_produces_individual_letrecs() {
        let (groups, singles) =
            count_binding_kinds("fn main() { fn a() { b() } fn b() { c() } fn c() { 42 } a() }");
        assert_eq!(groups, 0, "chain a→b→c should produce no LetRecGroup");
        assert_eq!(singles, 3, "chain should produce 3 individual LetRecs");
    }

    #[test]
    fn scc_mutual_recursion_produces_one_group() {
        let (groups, _singles) = count_binding_kinds(
            "fn main() { fn f(n) { if n <= 0 { 1 } else { g(n - 1) } } fn g(n) { if n <= 0 { 2 } else { f(n - 1) } } f(5) }",
        );
        assert_eq!(groups, 1, "mutual recursion should produce 1 LetRecGroup");
    }

    #[test]
    fn scc_separates_independent_from_cycle() {
        let (groups, singles) = count_binding_kinds(
            "fn main() { fn f(n) { g(n) } fn g(n) { f(n) } fn h() { 42 } f(1) + h() }",
        );
        assert_eq!(groups, 1, "f↔g should be 1 group");
        assert!(singles >= 1, "h should be a separate LetRec");
    }

    /// Each kind of evidence renders as the Core the old paths build for it:
    /// a global, a global applied to its context, or a parameter's binder
    /// followed through the superclass slots.
    #[test]
    fn render_dict_arg_builds_each_kind_of_dictionary() {
        use crate::types::{
            class_disposition::InstanceKey, class_id::ClassId, translate::DictArg,
            type_constructor::TypeConstructor,
        };

        let mut interner = Interner::new();
        let show = interner.intern("Show");
        let eq = interner.intern("Eq");
        let show_int = interner.intern("__dict_Show_Int");
        let eq_list = interner.intern("__dict_Eq_List");
        let eq_int = interner.intern("__dict_Eq_Int");
        let param = interner.intern("__dict_Ord");
        let key = |class, ty: &str| InstanceKey {
            class_id: ClassId::from_local_name(class),
            head_type_args: vec![InferType::Con(TypeConstructor::Int)],
            dict_type_key: ty.to_string(),
            own_comparison: true,
        };
        let types = HashMap::new();
        let mut lowerer = AstLowerer::new(&types, Some(&interner), None, None, None, None);
        let owner = ExprId(7);
        let binder = CoreBinder::new(crate::core::CoreBinderId(3), param);
        lowerer.dict_param_binders.insert((owner, 0), binder);
        let span = Span::default();
        let var = |expr: &CoreExpr| match expr {
            CoreExpr::Var { var, .. } => (var.name, var.binder),
            other => panic!("expected a variable, got {other:?}"),
        };

        let global = lowerer
            .render_dict_arg(&DictArg::Global { instance: key(show, "Int") }, span)
            .expect("a global");
        assert_eq!(var(&global), (show_int, None));

        let applied = lowerer
            .render_dict_arg(
                &DictArg::Applied {
                    instance: key(eq, "List"),
                    context: vec![DictArg::Global { instance: key(eq, "Int") }],
                },
                span,
            )
            .expect("an applied dictionary");
        let CoreExpr::App { func, args, .. } = &applied else {
            panic!("expected an application, got {applied:?}");
        };
        assert_eq!(var(func), (eq_list, None));
        assert_eq!(args.iter().map(var).collect::<Vec<_>>(), [(eq_int, None)]);

        let projected = lowerer
            .render_dict_arg(&DictArg::Param { owner, index: 0, path: vec![0] }, span)
            .expect("a parameter's superclass");
        let CoreExpr::TupleField { object, index: 0, .. } = &projected else {
            panic!("expected slot 0 of the parameter, got {projected:?}");
        };
        assert_eq!(var(object), (param, Some(binder.id)));

        let unknown_owner = DictArg::Param { owner: ExprId(8), index: 0, path: Vec::new() };
        assert!(lowerer.render_dict_arg(&unknown_owner, span).is_none());
    }
}
