use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use crate::{
    ast::free_vars::collect_free_vars_in_function_body,
    diagnostics::{
        CONSTRUCTOR_ARITY_MISMATCH, Diagnostic, DiagnosticBuilder,
        compiler_errors::{
            call_arg_type_mismatch, fun_arity_mismatch, fun_param_type_mismatch,
            fun_return_type_mismatch, if_branch_type_mismatch, occurs_check_failure,
            type_unification_error, wrong_argument_count,
        },
        diagnostic_for,
        position::Span,
        text_similarity::levenshtein_distance,
    },
    syntax::{
        Identifier,
        block::Block,
        data_variant::DataVariant,
        effect_expr::EffectExpr,
        expression::{ExprId, Expression, MatchArm},
        interner::Interner,
        program::Program,
        statement::{FunctionTypeParam, Statement},
        type_expr::TypeExpr,
    },
    types::{
        TypeVarId,
        assoc_type::normalize_scheme,
        class_env::{ClassDef, ClassEnv, MethodSig},
        infer_effect_row::InferEffectRow,
        infer_type::InferType,
        quantify::{MonoRestriction, QuantifySpec, decide_quantification},
        scheme::{Scheme, generalize},
        type_constructor::TypeConstructor,
        type_env::TypeEnv,
        type_subst::TypeSubst,
        unify::unify_core,
        unify_error::{UnifyError, UnifyErrorDetail, UnifyErrorKind},
    },
};

mod adt;
pub mod boundary;
pub mod constraint;
mod display;
mod effects;
mod expression;
mod function;
mod holes;
mod pattern_coverage;
mod pattern_coverage_adapter;
mod private_types;
mod solver;
mod statement;
pub mod static_type_validation;
mod unification;

use effects::AmbientEffects;

pub use display::{display_infer_type, render_scheme_canonical};
/// Shared with the VM codegen so it can recognise typed holes (`_` / `_name`) and
/// defer to HM inference's `E469` instead of also reporting `E004`.
pub(crate) use holes::is_hole_name;
pub use private_types::PrivateTypes;

// ─────────────────────────────────────────────────────────────────────────────
// Shared type definitions
// ─────────────────────────────────────────────────────────────────────────────

// ── ADT metadata ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct AdtConstructorTypeInfo {
    adt_name: Identifier,
    type_params: Vec<Identifier>,
    fields: Vec<TypeExpr>,
    /// Field names for named-field variants (Proposal 0152).
    /// `None` for positional variants. When `Some`, length matches `fields`.
    field_names: Option<Vec<Identifier>>,
}

// ── Diagnostic context ───────────────────────────────────────────────────────

/// Reporting mode for HM unification diagnostics.
#[derive(Debug, Clone)]
pub enum ReportContext {
    Plain,
    IfBranch { then_span: Span, else_span: Span },
    MatchArm { first_span: Span, arm_span: Span, arm_index: usize },
    CallArg { fn_name: Option<String>, fn_def_span: Option<Span> },
}

// ── Inference input specs ─────────────────────────────────────────────────────

/// Immutable inputs require to infer a named function declaration.
///
/// This bundles syntax nodes captured from a `Statement::Function` so the
/// inference entrypoint can accept one parameter object instead of many
/// positional arguments.
#[derive(Debug, Clone, Copy)]
struct FnInferInput<'a> {
    name: Identifier,
    fn_span: Span,
    /// The `Statement::Function` id; the implication this definition closes
    /// is keyed by it, and so are its dictionary parameters.
    definition: ExprId,
    type_params: &'a [FunctionTypeParam],
    parameters: &'a [Identifier],
    parameter_types: &'a [Option<TypeExpr>],
    return_type: &'a Option<TypeExpr>,
    effects: &'a [EffectExpr],
    body: &'a Block,
    /// Whether the body is the call of a primop that the parser wrote for an
    /// `intrinsic fn`.
    is_intrinsic: bool,
}

/// Immutable inputs required to infer a lambda expression.
#[derive(Debug, Clone, Copy)]
struct LambdaInferInput<'a> {
    parameters: &'a [Identifier],
    parameter_types: &'a [Option<TypeExpr>],
    return_type: &'a Option<TypeExpr>,
    effects: &'a [EffectExpr],
    body: &'a Block,
}

/// Immutable inputs required to infer a call expression.
#[derive(Debug, Clone, Copy)]
struct CallInferInput<'a> {
    function: &'a Expression,
    arguments: &'a [Expression],
    span: Span,
}

/// Immutable inputs required to finalize one binding's scheme.
///
/// Grouped because the finalization now needs the binder's identity as well as
/// its type: a definition's obligations become an [`constraint::Implication`],
/// and an implication has to say which definition it belongs to.
#[derive(Debug, Clone, Copy)]
struct BindingSchemeSpec<'a> {
    infer_type: &'a InferType,
    env_free_vars: &'a HashSet<TypeVarId>,
    window: constraint::CaptureWindow,
    mode: MonoRestriction,
    binder: Identifier,
    span: Span,
    /// The function definition's id. `None` for a `let`, which never
    /// generalizes a context and so never closes an implication.
    definition: Option<ExprId>,
}

/// Immutable inputs required to infer a match expression.
#[derive(Debug, Clone, Copy)]
struct MatchInferInput<'a> {
    scrutinee: &'a Expression,
    arms: &'a [MatchArm],
    span: Span,
}

// ─────────────────────────────────────────────────────────────────────────────
// Inference context
// ─────────────────────────────────────────────────────────────────────────────

struct InferCtx<'a> {
    env: TypeEnv,
    interner: &'a Interner,
    errors: Vec<Diagnostic>,
    file_path: Arc<str>,
    /// Accumulated global substitution — grows monotonically as constraints
    /// are solved.  Apply this to any `Ty` retrieved from the env to obtain
    /// its most-resolved form.
    subst: TypeSubst,
    expr_types: HashMap<ExprId, InferType>,
    module_member_schemes: HashMap<(Identifier, Identifier), Scheme>,
    task_module_bindings: HashSet<Identifier>,
    task_spawn_exposed: bool,
    records: TypeRecords,
    known_flow_names: HashSet<Identifier>,
    flow_module_symbol: Identifier,
    adt_constructor_types: HashMap<Identifier, AdtConstructorTypeInfo>,
    /// Reverse index: ADT name → type parameters. Avoids linear scan over
    /// `adt_constructor_types` when only per-ADT metadata is needed.
    adt_type_params: HashMap<Identifier, Vec<Identifier>>,
    private_types: PrivateTypes,
    effect_op_signatures: HashMap<(Identifier, Identifier), Scheme>,
    effect_row_aliases: HashMap<Identifier, EffectExpr>,
    effect_checks: effects::EffectChecks,
    handled_effects: Vec<Identifier>,
    /// Deduplication set for unification diagnostics. Keyed by a hash of
    /// (expected_type, actual_type) so the same mismatch is reported at most once.
    seen_error_keys: HashSet<u64>,
    /// Constraint log records every constraint generated during inference.
    /// Currently populated alongside eager solving for observability and
    /// future deferred-solving support.
    contraint_log: Vec<constraint::Constraint>,
    /// Deferred constraints awaiting batch solving. Empty under the current
    /// eager model; used by [`Self::solve_deferred_constraints`].
    deferred_constraints: Vec<constraint::Constraint>,
    /// Type class environment for constraint generation (Proposal 0145).
    class_env: Option<crate::types::class_env::ClassEnv>,
    /// Owning module while walking a module body. This is the first scope in
    /// which a bare class name may be resolved without ambiguity.
    current_module: crate::types::class_id::ModulePath,
    /// Source import aliases used to resolve qualified class methods before
    /// the semantic `ClassId` is carried into the rest of inference.
    module_aliases: HashMap<Identifier, Identifier>,
    /// Accumulated type class constraints (e.g., `Num<a>` from `x + y`).
    ///
    /// A tree rather than a list since Proposal 0183 R1: `simple` is the
    /// emission log bindings slice their capture windows out of, and
    /// `implications` will carry each binding's residue against the context it
    /// quantified.
    class_constraints: constraint::WantedConstraints,
    /// Resolved class-method dispatches, keyed by the function-position
    /// `ExprId` of each class-method call site. Populated in
    /// `propagate_resolved_class_call_effects` once the matching
    /// instance is known; drained into `InferProgramResult` in
    /// `build_infer_result`. The LSP reads this for goto-definition on
    /// class-method calls.
    class_method_dispatch: HashMap<ExprId, ClassDispatch>,
    /// Every call inference classified as a call to a class method, whether
    /// or not it could raise the method's predicate (0.0.8 plan, step 1e).
    class_method_calls: HashSet<ExprId>,
    /// Schemes of the unit's private module members, by (module, member).
    /// Kept apart from `module_member_schemes`, which feeds interfaces.
    private_member_schemes: HashMap<(Identifier, Identifier), Scheme>,
    /// Type variables allocated as fallback after inference failures.
    /// These are "tainted" — if they appear in a binding's resolved type,
    /// the binding has unresolved inference even if the scheme is mono.
    fallback_vars: HashSet<TypeVarId>,
    /// Type variables introduced by `Scheme::instantiate(...)` at expression
    /// use sites. Surviving unresolved vars from this set are expected to be
    /// resolved by later call-site unification and should not trigger E430.
    instantiated_expr_vars: HashSet<TypeVarId>,
    /// The expression currently being inferred, so a predicate raised while
    /// checking it can record which site owes the evidence. Saved and restored
    /// around each `infer_expression`, so a nested expression does not leave
    /// its id behind for its parent's predicates.
    current_expr: Option<ExprId>,
    /// The function of the call being inferred, until it is inferred itself. A
    /// class method anywhere else is a value.
    callee: Option<ExprId>,
    /// Rigid (skolem) type variables introduced by a declared signature
    /// (Proposal 0159). A skolem cannot be unified with anything other than
    /// itself; `unify_core` enforces this inline via the threaded
    /// `skolems` parameter. Unmarked when the declaring function's scope
    /// exits so downstream uses treat them as flexible.
    skolem_vars: HashSet<TypeVarId>,
    /// What function bodies record for the checks run once they are inferred.
    body_facts: BodyFacts,
    /// Source-level name for each skolem (the type parameter identifier),
    /// used to render readable E305 diagnostics.
    skolem_names: HashMap<TypeVarId, Identifier>,
    /// The declared type parameters of each function whose body is currently
    /// being inferred, innermost last.
    ///
    /// A signature's `tp_map` reaches its parameters and return type directly,
    /// but statements in the body need it too: a `let` annotation may name the
    /// function's own type parameter, and without the map that name converts
    /// to a nominal `Adt` type instead of the signature's rigid variable
    /// (KI-058). A stack rather than a flat map so a nested function's
    /// same-named parameter shadows the outer one instead of colliding with
    /// it — which is why [`skolem_names`](Self::skolem_names), keyed by var
    /// id, cannot serve this purpose inverted.
    signature_type_params: Vec<HashMap<Identifier, TypeVarId>>,
    /// Pre-resolved class name symbols for constraint emission in operators.
    /// `None` if the class is not declared in the current program.
    class_sym_eq: Option<Identifier>,
    class_sym_ord: Option<Identifier>,
    class_sym_num: Option<Identifier>,
    /// The reserved module owning field-access predicates (Proposal 0184).
    /// `None` when the class prelude was never registered — an embedder
    /// running inference with no classes — in which case field access keeps
    /// its pre-0184 behaviour and allocates a hole.
    field_predicate_module: Option<crate::types::class_id::ModulePath>,
    /// The reserved predicate name every tuple projection is raised under.
    tuple_predicate_name: Option<Identifier>,
    class_sym_add: Option<Identifier>,
    class_sym_semigroup: Option<Identifier>,
    /// Typed holes (`_` / `_name`) recorded during inference. Finalized in
    /// [`build_infer_result`] into `TYPED HOLE` diagnostics once the substitution
    /// is complete.
    holes: Vec<holes::HoleInfo>,
}

impl<'a> InferCtx<'a> {
    /// Format an `InferType` for user-facing diagnostics, resolving ADT
    /// symbols to their human-readable names via the interner, and naming a
    /// declared type parameter as its signature does.
    fn display_type(&self, ty: &InferType) -> String {
        // @KI-304: every other variable prints as `_`, so without the names a
        // swapped `(a, b)` reads "expected `(_, _)`, found `(_, _)`".
        let mut names = TypeSubst::empty();
        for (var, name) in &self.skolem_names {
            names.insert(*var, InferType::Con(TypeConstructor::Adt(*name)));
        }
        display_infer_type(&ty.apply_type_subst(&names), self.interner)
    }

    /// Construct a fresh inference context for one compilation unit.
    ///
    /// This initializes:
    /// - a new [`TypeEnv`] pre-populated with `preloaded_base_schemes`,
    /// - lookup tables for module-member HM schemes and effect operation
    ///   signatures loaded from earlier compiler phases,
    /// - interner-backed naming context and file-path metadata used by
    ///   diagnostics,
    /// - empty substitution/error/trace state used during inference.
    ///
    /// The resulting context is ready to infer top-level declarations and
    /// expressions while preserving deterministic ids and diagnostics for this
    /// source file.
    ///
    /// Parameters:
    /// - `interner`: shared symbol table used for display and name resolution.
    /// - `file_path`: source path to stamp diagnostics with origin metadata.
    /// - `preloaded_base_schemes`: HM schemes for Flow runtime bindings.
    /// - `preloaded_module_member_schemes`: HM schemes for imported module
    ///   members, keyed by `(module, member)`.
    /// - `known_flow_names`: fast-membership set for names belonging to Flow.
    /// - `flow_module_symbol`: canonical symbol identifying the Flow module.
    /// - `preloaded_effect_op_signatures`: generalized signatures for effect
    ///   operations,
    ///   keyed by `(effect, operation)`.
    fn new(interner: &'a Interner, config: InferCtxConfig) -> Self {
        let InferCtxConfig {
            file_path,
            preloaded_base_schemes,
            preloaded_module_member_schemes,
            task_module_bindings,
            task_spawn_exposed,
            known_flow_names,
            flow_module_symbol,
            preloaded_effect_op_signatures,
            effect_row_aliases,
        } = config;
        InferCtx {
            env: seeded_type_env(preloaded_base_schemes, &preloaded_module_member_schemes),
            interner,
            errors: Vec::new(),
            file_path,
            subst: TypeSubst::empty(),
            expr_types: HashMap::new(),
            module_member_schemes: preloaded_module_member_schemes,
            task_module_bindings,
            task_spawn_exposed,
            records: TypeRecords::default(),
            known_flow_names,
            flow_module_symbol,
            adt_constructor_types: HashMap::new(),
            adt_type_params: HashMap::new(),
            private_types: PrivateTypes::default(),
            effect_op_signatures: preloaded_effect_op_signatures,
            effect_row_aliases,
            effect_checks: effects::EffectChecks::default(),
            handled_effects: Vec::new(),
            seen_error_keys: HashSet::new(),
            contraint_log: Vec::new(),
            deferred_constraints: Vec::new(),
            fallback_vars: HashSet::new(),
            instantiated_expr_vars: HashSet::new(),
            current_expr: None,
            callee: None,
            skolem_vars: HashSet::new(),
            body_facts: BodyFacts::default(),
            skolem_names: HashMap::new(),
            signature_type_params: Vec::new(),
            class_env: None,
            current_module: crate::types::class_id::ModulePath::EMPTY,
            module_aliases: HashMap::new(),
            class_constraints: constraint::WantedConstraints::default(),
            class_method_dispatch: HashMap::new(),
            class_method_calls: HashSet::new(),
            private_member_schemes: HashMap::new(),
            class_sym_eq: None,
            class_sym_ord: None,
            class_sym_num: None,
            field_predicate_module: field_predicate_module(interner),
            tuple_predicate_name: interner.lookup(crate::types::class_id::TUPLE_PREDICATE_NAME),
            class_sym_add: None,
            class_sym_semigroup: None,
            holes: Vec::new(),
        }
    }

    /// Record a typed hole (an unbound `_` / `_name`): allocate a fresh ordinary
    /// inference variable (so surrounding unification fixes its type) and remember
    /// it for finalization. Returns the variable's type.
    fn record_hole(&mut self, name: Identifier, span: Span) -> InferType {
        let ty = self.env.alloc_infer_type_var();
        if let InferType::Var(var) = ty {
            self.holes.push(holes::HoleInfo { name, span, var });
        }
        ty
    }

    /// Return whether a type is fully concrete (no unresolved type variables).
    fn is_fully_concrete(ty: &InferType) -> bool {
        ty.is_concrete()
    }

    /// Allocate a fresh type variable and mark it as a fallback from an
    /// inference failure. Fallback vars are tracked so the static type
    /// validation pass can distinguish them from legitimately polymorphic
    /// variables.
    fn alloc_fallback_var(&mut self) -> InferType {
        let ty = self.env.alloc_infer_type_var();
        if let InferType::Var(v) = &ty {
            self.fallback_vars.insert(*v);
        }
        ty
    }

    /// Record fresh vars created by expression-site scheme instantiation.
    fn record_instantiated_expr_vars<I>(&mut self, vars: I)
    where
        I: IntoIterator<Item = TypeVarId>,
    {
        self.instantiated_expr_vars.extend(vars);
    }

    /// Instantiate `scheme` for one use of the name it types, and raise the
    /// predicates the use owes.
    ///
    /// The use is recorded under `use_id`, so lowering can write its type
    /// arguments (proposal 0213). A monomorphic use has none, and the
    /// expression's own type says all there is to say about it.
    fn instantiate_use(&mut self, scheme: Scheme, use_id: Option<ExprId>, span: Span) -> InferType {
        let (ty, mapping, constraints) = scheme.instantiate(&mut self.env.counter);
        for &fresh in mapping.values() {
            self.env.record_var_level(fresh);
        }
        self.record_instantiated_expr_vars(mapping.values().copied());
        self.emit_scheme_constraints(&constraints, span);
        if let Some(use_id) = use_id.filter(|id| id.is_set())
            && !scheme.forall.is_empty()
        {
            self.records.uses.insert(use_id, SchemeUse::new(scheme, &mapping));
        }
        ty
    }

    /// Record a constraint in the log for observability and future deferred solving.
    fn record_constraint(&mut self, constraint: constraint::Constraint) {
        self.contraint_log.push(constraint);
    }

    /// Emit a type class constraint (e.g., `Num<a>` from `x + y`).
    ///
    /// The constraint is recorded for downstream phases (Step 4: solving).
    /// Currently informational — does not affect type inference behavior.
    fn emit_class_constraint(
        &mut self,
        class_name: Identifier,
        type_arg: InferType,
        span: Span,
        origin: constraint::WantedClassConstraintOrigin,
    ) {
        self.emit_class_constraint_args(class_name, vec![type_arg], span, origin);
    }

    /// Emit a type class constraint with the full resolved class head.
    ///
    /// This is used for multi-parameter classes such as `Convert<a, b>`,
    /// where a method call may constrain more than one type argument.
    fn emit_class_constraint_args(
        &mut self,
        class_name: Identifier,
        type_args: Vec<InferType>,
        span: Span,
        origin: constraint::WantedClassConstraintOrigin,
    ) {
        let resolved = self
            .class_env
            .as_ref()
            .and_then(|env| env.resolve_class_id(self.current_module, class_name));
        let class_id = resolved
            .unwrap_or_else(|| crate::types::class_id::ClassId::from_local_name(class_name));
        self.emit_class_constraint_args_for_id(class_id, class_name, type_args, span, origin);
    }

    /// Emit a wanted class constraint whose class identity is already known.
    ///
    /// The name-taking [`Self::emit_class_constraint_args`] resolves the
    /// spelling to a [`ClassId`] first; callers that already hold one — a
    /// resolved method call, say — come here directly so the identity is never
    /// round-tripped through a name that two modules could share.
    ///
    /// [`ClassId`]: crate::types::class_id::ClassId
    pub(super) fn emit_class_constraint_args_for_id(
        &mut self,
        class_id: crate::types::class_id::ClassId,
        class_name: Identifier,
        type_args: Vec<InferType>,
        span: Span,
        origin: constraint::WantedClassConstraintOrigin,
    ) {
        let expr = self.current_expr;
        self.class_constraints.simple.push(constraint::WantedClassConstraint {
            class_name,
            class_id,
            type_args: type_args.clone(),
            span,
            expr,
            origin,
        });
        self.record_constraint(constraint::Constraint::Class {
            class_name,
            class_id,
            type_args,
            span,
        });
    }

    /// Re-emit instantiated scheme constraints into the current inference state.
    ///
    /// Generalized constraints are attached to schemes at definition sites, and
    /// this helper materializes them again when a constrained binding is used so
    /// downstream solving and dictionary elaboration can see the call-site
    /// obligations.
    fn emit_scheme_constraints(
        &mut self,
        constraints: &[constraint::SchemeConstraint],
        span: Span,
    ) {
        let expr = self.current_expr;
        for constraint in constraints {
            let type_args = constraint.type_args.clone();
            self.class_constraints.simple.push(constraint::WantedClassConstraint {
                class_name: constraint.class_name,
                class_id: constraint.class_id,
                type_args: type_args.clone(),
                span,
                expr,
                origin: match constraint.index {
                    Some(key) => constraint::WantedClassConstraintOrigin::Index(key),
                    None => constraint::WantedClassConstraintOrigin::SchemeUse,
                },
            });
            self.record_constraint(constraint::Constraint::Class {
                class_name: constraint.class_name,
                class_id: constraint.class_id,
                type_args,
                span,
            });
        }
    }

    /// Finalize one binding's type-class obligations before generalization.
    ///
    /// This validates concrete obligations, applies numeric defaulting for
    /// truly ambiguous `Num` variables, and returns the resulting scheme.
    fn finalize_binding_scheme(&mut self, spec: BindingSchemeSpec<'_>) -> Scheme {
        let relevant_constraints = self.class_constraints.captured_since(spec.window);
        let mut finalized = decide_quantification(QuantifySpec {
            infer_type: spec.infer_type,
            env_free_vars: spec.env_free_vars,
            constraints: &relevant_constraints,
            current_subst: &self.subst,
            class_env: self.class_env.as_ref(),
            interner: self.interner,
            restriction: spec.mode,
            is_instance_method: crate::types::class_env::is_generated_instance_method(
                self.interner.resolve(spec.binder),
            ),
        });
        // Only a `Definition`'s obligation actually transfers: elaboration
        // rewrites its call sites to pass the dictionary. A nested binding
        // cannot receive a dictionary parameter, so a predicate it
        // "generalizes" is discharged nowhere and has to stay visible to the
        // whole-program solve — which is what reports it (E459 on
        // `let ignored = convert(42)`). This is the monomorphism
        // restriction's reason for existing, in the one place Flux needs it.
        if spec.mode == MonoRestriction::Generalize {
            self.close_definition_scope(&spec, &finalized);
        } else if !finalized.scheme_constraints.is_empty() {
            // An index predicate needs no dictionary, so it does transfer.
            let raised = self.class_constraints.simple.split_off(spec.window.simple);
            self.leave_to_enclosing_scope(raised, &finalized);
        }
        if !finalized.default_subst.is_empty() {
            self.subst = std::mem::take(&mut self.subst).compose(&finalized.default_subst);
        }
        self.errors.extend(std::mem::take(&mut finalized.diagnostics));

        finalized.into_scheme()
    }

    /// Proposal 0179 Stage 4's improvement: a multi-parameter predicate whose
    /// known arguments match exactly one instance takes the unknown ones from
    /// that instance's head.
    ///
    /// `let s = convert(42)` wants `Convert<Int, ?b>`. With `Convert<Int,
    /// String>` the only instance compatible with `Int`, `?b` can only be
    /// `String`, as a functional dependency would say — and nothing else will
    /// ever fix it. This is the one place it can be fixed: the answer has to
    /// reach the substitution before the binding is generalized or defaulted,
    /// so that the predicate is then solved like any other. Lowering used to
    /// make the same choice after inference (`unique_instance_for_known_args`),
    /// too late for the type of `s`.
    ///
    /// A predicate with every argument unknown is the dictionary-passing case
    /// and is left alone, as is one with two or more candidates (E459) or none
    /// (E444).
    ///
    /// A signature's rigid variable counts as *known*: it is the caller's to
    /// choose, so `via<a: Convert>`'s `Convert<a, String>` is never improved to
    /// `Convert<Int, String>`. Callers therefore run this while the enclosing
    /// signatures' variables are still marked rigid.
    pub(super) fn improve_from_sole_candidates(&mut self, window: constraint::CaptureWindow) {
        let Some(class_env) = self.class_env.as_ref() else {
            return;
        };
        let mut improvements: Vec<(InferType, InferType)> = Vec::new();
        for constraint in self.class_constraints.captured_since(window) {
            if constraint.type_args.len() < 2 {
                continue;
            }
            let args: Vec<InferType> =
                constraint.type_args.iter().map(|arg| arg.apply_type_subst(&self.subst)).collect();
            let known: Vec<Option<InferType>> = args
                .iter()
                .map(|arg| match arg {
                    InferType::Var(var) if !self.skolem_vars.contains(var) => None,
                    other => Some(other.clone()),
                })
                .collect();
            if known.iter().all(Option::is_none) || known.iter().all(Option::is_some) {
                continue;
            }
            let mut candidates = class_env.instances_matching_known_args_by_id(
                constraint.class_id,
                &known,
                self.interner,
            );
            let (Some(instance), None) = (candidates.next(), candidates.next()) else {
                continue;
            };
            // The instance's own variables become fresh ones, so a head like
            // `Convert<Int, List<a>>` improves `?b` to `List<?c>`.
            let mut head_vars = HashMap::new();
            for head in &instance.type_args {
                collect_head_type_variables(head, self.interner, &mut head_vars);
            }
            let head_vars: HashMap<Identifier, TypeVarId> =
                head_vars.into_keys().map(|name| (name, self.env.alloc_type_var_id())).collect();
            for ((arg, known), head) in args.iter().zip(&known).zip(&instance.type_args) {
                if known.is_some() {
                    continue;
                }
                if let Some(head_ty) = crate::types::type_env::TypeEnv::infer_type_from_type_expr(
                    head,
                    &head_vars,
                    self.interner,
                ) {
                    improvements.push((arg.clone(), head_ty));
                }
            }
        }
        for (arg, head_ty) in improvements {
            self.unify_silent(&arg, &head_ty);
        }
    }

    /// Move a definition's obligations out of the enclosing scope and into an
    /// implication carrying the context it quantified.
    ///
    /// This is GHC's `emitResidualConstraints`
    /// (`compiler/GHC/Tc/Solver.hs`): the predicates the scheme retained become
    /// the scope's *givens*, and what the body raised lives inside it. It
    /// replaces the span-keyed removal Stage 1 used, whose key —
    /// `(start, end, class)` — could not distinguish two predicates emitted at
    /// one site for one class, which is what left the higher-kinded
    /// `ExplicitBound` predicates behind.
    ///
    /// A predicate the solver generalized *is* the context, and it stays in the
    /// scope as a wanted: the whole-program solve discharges it from the
    /// givens, which is what records the evidence its call site needs —
    /// `lt(x, y)` inside `fn f<a: Ord>` is answered by `f`'s own dictionary.
    /// GHC does the same (`d_wanted = d_param`). Dropping it, as this used to,
    /// left the commonest method call in a constrained body with no evidence
    /// at all (0.0.8 plan, step 1b′).
    fn close_definition_scope(
        &mut self,
        spec: &BindingSchemeSpec<'_>,
        finalized: &crate::types::quantify::Quantified,
    ) {
        let mut scope = self.class_constraints.close_window(spec.window);
        debug_assert_eq!(
            scope.simple.len(),
            finalized.dispositions.len(),
            "every captured predicate must carry exactly one disposition"
        );
        // An index predicate has no evidence to find in here. Its caller raises
        // one the scheme kept; any other waits for the definition around this
        // one, whose parameter the collection can be.
        let (indexes, rest) =
            std::mem::take(&mut scope.simple).into_iter().partition(|c| c.index_key().is_some());
        scope.simple = rest;
        self.leave_to_enclosing_scope(indexes, finalized);

        // Use the decision, do not re-derive it. Recomputing
        // `free_vars() - env_free_vars` here reaches the same base set but
        // skips the field-predicate pinning `decide_quantification` applied, so
        // the implication would claim to quantify exactly the receiver
        // variables that were deliberately withheld — and the predicate `split`
        // deferred to this scope would then be discharged against a variable
        // the enclosing solve believes is bound here.
        //
        // The two derivations were instrumented and compared across the type
        // inference suites, `examples/guide` and `tests/parity` — ~190 programs
        // including the whole stdlib — and never diverged, so this is a latent
        // contradiction rather than a fixed bug. It is corrected because a
        // second derivation of the quantified set is the thing proposal 0186
        // exists to remove, not because a program was observed to miscompile.
        let quantified: Vec<TypeVarId> = finalized.forall.clone();

        self.class_constraints.implications.push(constraint::Implication {
            givens: finalized.scheme_constraints.clone(),
            quantified,
            wanted: scope,
            span: spec.span,
            binder: spec.binder,
            definition: spec.definition.expect("only a function definition closes an implication"),
        });
    }

    /// Raise `predicates` in the scope around the binding, but not an index
    /// predicate that `finalized` keeps on its scheme.
    fn leave_to_enclosing_scope(
        &mut self,
        predicates: Vec<constraint::WantedClassConstraint>,
        finalized: &crate::types::quantify::Quantified,
    ) {
        let kept = finalized.scheme_constraints.iter().filter(|kept| kept.index.is_some());
        let kept: Vec<_> = kept.map(|kept| (kept.index, &kept.type_args)).collect();
        for predicate in predicates {
            let args: Vec<_> =
                predicate.type_args.iter().map(|arg| arg.apply_type_subst(&self.subst)).collect();
            if predicate.index_key().is_none() || !kept.contains(&(predicate.index_key(), &args)) {
                self.class_constraints.simple.push(predicate);
            }
        }
    }

    /// Mark a type variable as rigid (skolem) for the duration of a checked
    /// signature (Proposal 0159). While marked, `unify_core` rejects any
    /// attempt to bind `v` to a non-identical type.
    pub(super) fn mark_skolem(&mut self, v: TypeVarId, name: Identifier) {
        self.skolem_vars.insert(v);
        self.skolem_names.insert(v, name);
    }

    /// Unmark a set of skolems; called when leaving the declared-signature
    /// scope so the variables can behave flexibly in downstream contexts.
    pub(super) fn unmark_skolems(&mut self, vs: &[TypeVarId]) {
        for v in vs {
            self.skolem_vars.remove(v);
            self.skolem_names.remove(v);
        }
    }

    /// `env_free` with the type parameters of the signatures being checked,
    /// none of which a binding in their bodies may quantify over.
    ///
    /// @KI-304: such a binding's annotation can name one that no variable in
    /// scope mentions, as the `Option<a>` of a helper inside `fn none<a>()`.
    fn with_enclosing_skolems(&self, mut env_free: HashSet<TypeVarId>) -> HashSet<TypeVarId> {
        env_free.extend(&self.skolem_vars);
        env_free
    }

    /// The scheme of `class`'s `method`, with the associated types in it
    /// recognized and its effect aliases expanded. Classes are collected before
    /// the program's aliases are, so `with IO` is still written so in them.
    fn class_method_scheme(
        &self,
        class_env: &ClassEnv,
        class: &ClassDef,
        method: &MethodSig,
    ) -> Scheme {
        let mut scheme = class.method_scheme(method, self.interner);
        self.normalize_method_scheme(&mut scheme, class_env);
        scheme
    }

    /// Reduce the associated types and expand the effect aliases in the type a
    /// class declares for a method.
    fn normalize_method_scheme(&self, scheme: &mut Scheme, class_env: &ClassEnv) {
        normalize_scheme(scheme, class_env, self.interner);
        scheme.infer_type = self.expand_type_effect_aliases(&scheme.infer_type);
    }

    /// Check if a name is a known class method. Returns its canonical class
    /// identity; short names are used only while resolving the source name.
    fn lookup_class_method(&self, name: Identifier) -> Option<crate::types::class_id::ClassId> {
        let class_env = self.class_env.as_ref()?;
        class_env.resolve_method_class_id(self.current_module, name)
    }
}

/// The module the built-in field predicates belong to, if it was interned.
fn field_predicate_module(interner: &Interner) -> Option<crate::types::class_id::ModulePath> {
    interner
        .lookup(crate::types::class_id::FIELD_PREDICATE_MODULE)
        .map(crate::types::class_id::ModulePath::from_identifier)
}

struct InferCtxConfig {
    file_path: Arc<str>,
    preloaded_base_schemes: HashMap<Identifier, Scheme>,
    preloaded_module_member_schemes: HashMap<(Identifier, Identifier), Scheme>,
    task_module_bindings: HashSet<Identifier>,
    task_spawn_exposed: bool,
    known_flow_names: HashSet<Identifier>,
    flow_module_symbol: Identifier,
    preloaded_effect_op_signatures: HashMap<(Identifier, Identifier), Scheme>,
    effect_row_aliases: HashMap<Identifier, EffectExpr>,
}

pub use display::suggest_type_name;
pub use effects::expand_type_effect_aliases;

/// Pre-loaded data arguments required by [`infer_program`].
///
/// Bundles the 6 data arguments constructed by the compiler before calling
/// into the HM inference pass, keeping the public API narrow and position-safe.
///
/// # Examples
///
/// ```text
/// let cfg = InferProgramConfig {
///     file_path: Some("examples/app.flx".into()),
///     preloaded_base_schemes: HashMap::new(),
///     preloaded_module_member_schemes: HashMap::new(),
///     known_flow_names: HashSet::new(),
///     flow_module_symbol,
///     preloaded_effect_op_signatures: HashMap::new(),
/// };
/// ```
pub struct InferProgramConfig {
    pub file_path: Option<Arc<str>>,
    pub preloaded_base_schemes: HashMap<Identifier, Scheme>,
    pub preloaded_module_member_schemes: HashMap<(Identifier, Identifier), Scheme>,
    pub task_module_bindings: HashSet<Identifier>,
    pub task_spawn_exposed: bool,
    pub known_flow_names: HashSet<Identifier>,
    pub flow_module_symbol: Identifier,
    pub preloaded_effect_op_signatures: HashMap<(Identifier, Identifier), Scheme>,
    pub effect_row_aliases: HashMap<Identifier, EffectExpr>,
    /// Type class environment for constraint generation.
    pub class_env: Option<crate::types::class_env::ClassEnv>,
    /// `Statement::Data` declarations from earlier compilation units whose
    /// constructors must be in scope for this program (proposal 0176 REPL:
    /// `data` declared on an earlier line; the constructors carry their
    /// named-field metadata so a later line's `Point { x: .. }` / `{ ...p, .. }`
    /// resolves). Predeclared before the program's own constructors so a same-
    /// line rebind overrides. Empty for ordinary single-unit compiles.
    pub preloaded_adt_data: Vec<Statement>,
    /// Types other modules keep private, so a read of their fields is
    /// reported as that.
    pub private_types: PrivateTypes,
}

/// Run Algorithm W (Hindley-Milner) over the entire program.
///
/// Returns the resulting `TypeEnv` (can be queried for any identifier's
/// inferred scheme) and a list of type-error diagnostics.
///
/// Type errors are **non-fatal**: inference always completes, recovering with
/// fresh inference variables when unification fails. The compiler can then use the env to enrich
/// its own static type information without gating on type errors.
///
/// # Examples
///
/// ```text
/// let result = infer_program(&program, &interner, InferProgramConfig {
///     file_path: Some("main.flx".into()),
///     preloaded_base_schemes: base_schemes,
///     preloaded_module_member_schemes: module_member_schemes,
///     known_flow_names,
///     flow_module_symbol,
///     preloaded_effect_op_signatures: effect_op_signatures,
/// });
///
/// // Inference is resilient: diagnostics may be present,
/// // but a type environment is still returned.
/// let _env = result.type_env;
/// ```
pub fn infer_program(
    program: &Program,
    interner: &Interner,
    mut config: InferProgramConfig,
) -> InferProgramResult {
    let _timer = crate::shared::pass_times::start("infer");
    normalize_preloaded_schemes(&mut config, interner);
    let file: Arc<str> = config.file_path.unwrap_or_else(|| "".into());
    let mut ctx = InferCtx::new(
        interner,
        InferCtxConfig {
            file_path: file,
            preloaded_base_schemes: config.preloaded_base_schemes,
            preloaded_module_member_schemes: config.preloaded_module_member_schemes,
            task_module_bindings: config.task_module_bindings,
            task_spawn_exposed: config.task_spawn_exposed,
            known_flow_names: config.known_flow_names,
            flow_module_symbol: config.flow_module_symbol,
            preloaded_effect_op_signatures: config.preloaded_effect_op_signatures,
            effect_row_aliases: config.effect_row_aliases,
        },
    );
    collect_module_aliases(&program.statements, &mut ctx.module_aliases);
    init_class_env(&mut ctx, config.class_env, interner);
    // Predeclare preloaded constructors (e.g. earlier REPL lines' `data`) before
    // the program's own, so their named-field metadata is in scope and a same-
    // line rebind of an ADT still wins.
    ctx.predeclare_data_constructors_in_statements(&config.preloaded_adt_data);
    ctx.private_types = config.private_types;
    crate::shared::pass_times::time("infer statements", || ctx.infer_program(program));
    crate::shared::pass_times::time("deferred constraints", || ctx.solve_deferred_constraints());
    let mut result = crate::shared::pass_times::time("build result", || build_infer_result(ctx));
    result.records.imported_data = config.preloaded_adt_data;
    result
}

/// Map each import binding to the module it names, `alias` or not.
///
/// `import Flow.Task as Task` records `Task -> Flow.Task`, and a plain
/// `import Flow.Task` records `Flow.Task -> Flow.Task`, so a lookup keyed on
/// the binding as written always has a canonical module to fall back to.
/// Recurses into module bodies because a module may carry its own imports.
///
/// Note the direction: the key is what the *source* wrote. Anything resolving a
/// binding to its module must still consult the written spelling too — schemes
/// preloaded for an importing file are keyed by the binding, not the module.
fn collect_module_aliases(statements: &[Statement], aliases: &mut HashMap<Identifier, Identifier>) {
    for statement in statements {
        match statement {
            Statement::Import { name, alias, .. } => {
                aliases.insert(alias.unwrap_or(*name), *name);
            }
            Statement::Module { body, .. } => {
                collect_module_aliases(&body.statements, aliases);
            }
            _ => {}
        }
    }
}

/// Recognize the associated types in the schemes a program is inferred with.
fn normalize_preloaded_schemes(config: &mut InferProgramConfig, interner: &Interner) {
    let Some(class_env) = config.class_env.as_ref() else {
        return;
    };
    if !class_env.declares_associated_types() {
        return;
    }
    let base = config.preloaded_base_schemes.values_mut();
    for scheme in base.chain(config.preloaded_module_member_schemes.values_mut()) {
        normalize_scheme(scheme, class_env, interner);
    }
}

/// Expand the fallback set through the substitution and build resolved binding
/// schemes with `forall = free_vars(resolved) - fallback_vars`.
/// A fresh `TypeEnv` holding the preloaded base schemes, with its type-var
/// counter already advanced past every id those schemes use.
///
/// The two steps belong together: binding first would let a freshly allocated
/// var collide with one baked into a preloaded scheme body.
fn seeded_type_env(
    base: HashMap<Identifier, Scheme>,
    module_members: &HashMap<(Identifier, Identifier), Scheme>,
) -> TypeEnv {
    let mut env = TypeEnv::new();
    advance_counter_past_preloaded_schemes(&mut env, &base, module_members);
    for (name, scheme) in base {
        env.bind(name, scheme);
    }
    env
}

/// Advance the env's type-var counter past any TypeVarId used in preloaded
/// schemes so freshly-allocated vars in this pass cannot collide with IDs
/// baked into cross-pass scheme bodies (Proposal 0159).
fn advance_counter_past_preloaded_schemes(
    env: &mut TypeEnv,
    base: &HashMap<Identifier, Scheme>,
    module_members: &HashMap<(Identifier, Identifier), Scheme>,
) {
    let max_id = base
        .values()
        .chain(module_members.values())
        .flat_map(|s| {
            let mut ids: Vec<TypeVarId> = s.infer_type.free_vars().into_iter().collect();
            ids.extend(s.forall.iter().copied());
            ids
        })
        .max();
    if let Some(m) = max_id
        && env.counter <= m
    {
        env.counter = m + 1;
    }
}

/// Expand the fallback set through the substitution and build resolved binding
/// schemes with `forall = free_vars(resolved) - fallback_vars`.
fn resolve_binding_schemes(
    env: &TypeEnv,
    subst: &TypeSubst,
    fallback_vars: &HashSet<TypeVarId>,
) -> (HashSet<TypeVarId>, HashMap<Identifier, Scheme>) {
    // Expand fallback set: if a fallback var was unified with another var,
    // the target is also tainted.
    let mut expanded = fallback_vars.clone();
    for &fv in fallback_vars {
        let resolved = InferType::Var(fv).apply_type_subst(subst);
        if let InferType::Var(target) = resolved {
            expanded.insert(target);
        }
    }

    let schemes = env
        .visible_bindings()
        .map(|(name, scheme)| {
            let resolved_type = scheme.infer_type.apply_type_subst(subst);
            let mut forall: Vec<TypeVarId> =
                resolved_type.free_vars().into_iter().filter(|v| !expanded.contains(v)).collect();
            forall.extend(scheme.index_predicate_vars());
            forall.sort_unstable();
            forall.dedup();
            (
                name,
                Scheme {
                    forall,
                    constraints: scheme.constraints.clone(),
                    infer_type: resolved_type,
                },
            )
        })
        .collect();

    (expanded, schemes)
}

/// Discharge every `__field.name<Receiver, Field>` predicate (Proposal 0184).
///
/// Runs after all unification, which is the point of doing it here rather than
/// in the class solver: a receiver that any call site determines is determined
/// by now, and the tables that say which variants carry which field live on
/// [`InferCtx`], not on the `ClassEnv` the solver holds.
///
/// Each predicate is resolved against the receiver as it finally stands and
/// unified with the field-type argument, which is what makes the field type
/// propagate — GHC's functional dependency `x r -> a` on `HasField x r a`. A
/// receiver that is still unknown is reported: nothing later can decide it, and
/// leaving it would be the hole this proposal removes.
///
/// The predicates are removed from the wanted set either way. They are not
/// class obligations, carry no dictionary, and the solver has no rule for them.
fn discharge_field_predicates(ctx: &mut InferCtx<'_>) {
    let Some(module) = ctx.field_predicate_module else {
        return;
    };
    let mut pending = take_field_predicates(&mut ctx.class_constraints, module);
    // One predicate's answer can be the next one's receiver, as in
    // `corners(xs)[0]` and then `.1` of it.
    loop {
        let is_known = |c: &constraint::WantedClassConstraint| {
            !matches!(ctx.settled_type(&c.type_args[0]), InferType::Var(_) | InferType::Assoc(..))
        };
        let (known, unknown): (Vec<_>, Vec<_>) = pending.into_iter().partition(is_known);
        if known.is_empty() {
            return discharge_projections(ctx, unknown);
        }
        discharge_projections(ctx, known);
        pending = unknown;
    }
}

/// Discharge `predicates` with what is known of their receivers now.
fn discharge_projections(
    ctx: &mut InferCtx<'_>,
    predicates: Vec<constraint::WantedClassConstraint>,
) {
    for constraint in predicates {
        if let Some(key) = constraint.index_key() {
            ctx.discharge_index_predicate(&constraint, key);
            continue;
        }
        let [receiver, field_ty] = constraint.type_args.as_slice() else {
            continue;
        };
        let resolved_receiver = ctx.settled_type(receiver);
        if let constraint::WantedClassConstraintOrigin::TupleProjection { index } =
            constraint.origin
        {
            discharge_tuple_predicate(ctx, &constraint, &resolved_receiver, field_ty, index);
            continue;
        }
        match ctx.resolve_named_field_access(
            &resolved_receiver,
            constraint.class_name,
            constraint.span,
        ) {
            Some(resolved_field) => {
                ctx.unify_reporting(field_ty, &resolved_field, constraint.span);
            }
            None if ctx.report_private_field(
                &resolved_receiver,
                constraint.class_name,
                constraint.span,
            ) => {}
            None => {
                let receiver_display = ctx.display_type(&resolved_receiver);
                let field = ctx.interner.resolve(constraint.class_name).to_string();
                ctx.errors.push(
                    diagnostic_for(&crate::diagnostics::compiler_errors::UNRESOLVED_FIELD_RECEIVER)
                        .with_file(ctx.file_path.clone())
                        .with_span(constraint.span)
                        .with_message(format!(
                            "Cannot tell which type this is, so the field `{field}` cannot be \
                             resolved. Inferred receiver: `{receiver_display}`."
                        ))
                        .with_hint_text(format!(
                            "Annotate the value so `{field}` has a type to be looked up on."
                        )),
                );
            }
        }
    }
}

/// Discharge one `pair.<index>` predicate against the receiver as it finally
/// stands (Proposal 0185 stage 5).
///
/// Four outcomes, and the last three are the point of the predicate. A tuple
/// wide enough projects, and the element type is unified into the access so it
/// propagates. A tuple too narrow is an out-of-range projection, which the
/// guessed tuple shape used to accept by silently widening the receiver. A
/// known type that is no tuple has no such element. A receiver still unknown
/// is reported rather than left: nothing after this can decide it.
fn discharge_tuple_predicate(
    ctx: &mut InferCtx<'_>,
    constraint: &constraint::WantedClassConstraint,
    receiver: &InferType,
    element_ty: &InferType,
    index: usize,
) {
    if let InferType::Tuple(elements) = receiver {
        match elements.get(index) {
            Some(element) => {
                let element = element.clone();
                ctx.unify_reporting(element_ty, &element, constraint.span);
            }
            None => ctx.report_tuple_index_out_of_range(elements.len(), index, constraint.span),
        }
        return;
    }

    if !matches!(receiver, InferType::Var(_) | InferType::HktApp(..) | InferType::Assoc(..)) {
        ctx.report_not_a_tuple(receiver, index, constraint.span);
        return;
    }

    let receiver_display = ctx.display_type(receiver);
    ctx.errors.push(
        diagnostic_for(&crate::diagnostics::compiler_errors::UNRESOLVED_TUPLE_RECEIVER)
            .with_file(ctx.file_path.clone())
            .with_span(constraint.span)
            .with_message(format!(
                "Cannot tell which type this is, so the projection `.{index}` cannot be \
                 resolved. Inferred receiver: `{receiver_display}`."
            ))
            .with_hint_text(
                "Annotate the value with a tuple type so the element has a type to project."
                    .to_string(),
            ),
    );
}

/// Remove every field predicate from the tree, innermost scopes included.
fn take_field_predicates(
    wanted: &mut constraint::WantedConstraints,
    module: crate::types::class_id::ModulePath,
) -> Vec<constraint::WantedClassConstraint> {
    let mut taken: Vec<constraint::WantedClassConstraint> = Vec::new();
    let mut kept = Vec::with_capacity(wanted.simple.len());
    for constraint in std::mem::take(&mut wanted.simple) {
        if constraint.class_id.module == module {
            taken.push(constraint);
        } else {
            kept.push(constraint);
        }
    }
    wanted.simple = kept;
    for implication in &mut wanted.implications {
        taken.extend(take_field_predicates(&mut implication.wanted, module));
    }
    taken
}

/// Apply final substitution to all inferred types and build the result.
fn build_infer_result(mut ctx: InferCtx<'_>) -> InferProgramResult {
    finalize_holes(&mut ctx);
    discharge_field_predicates(&mut ctx);
    ctx.finish_effect_checks();
    let constraint_count = ctx.contraint_log.len();
    let (expanded_fallback, resolved_binding_schemes) =
        resolve_binding_schemes(&ctx.env, &ctx.subst, &ctx.fallback_vars);
    let resolved_instantiated_expr_vars =
        resolve_instantiated_expr_vars(&ctx.instantiated_expr_vars, &ctx.subst);
    let resolved_schemes = resolve_module_member_schemes(ctx.module_member_schemes, &ctx.subst);
    ctx.records.effect_aliases = std::mem::take(&mut ctx.effect_row_aliases);
    let records = resolve_type_records(ctx.records, &ctx.subst, &expanded_fallback);
    let resolved_expr_types = resolve_expr_types(ctx.expr_types, &ctx.subst);
    let resolved_class_constraints = resolve_class_constraints(ctx.class_constraints, &ctx.subst);
    ctx.env.apply_row_subst(&ctx.subst);

    InferProgramResult {
        type_env: ctx.env,
        diagnostics: ctx.errors,
        expr_types: resolved_expr_types,
        module_member_schemes: resolved_schemes,
        constraint_count,
        class_constraints: resolved_class_constraints,
        fallback_vars: expanded_fallback,
        instantiated_expr_vars: resolved_instantiated_expr_vars,
        resolved_binding_schemes,
        records,
        class_method_dispatch: ctx.class_method_dispatch,
        class_method_calls: ctx.class_method_calls,
        private_member_schemes: resolve_module_member_schemes(
            ctx.private_member_schemes,
            &ctx.subst,
        ),
    }
}

/// Resolve each recorded typed hole through the final substitution and emit a
/// `TYPED HOLE` diagnostic (`found hole _ : T` plus the in-scope bindings that
/// fit). Runs once the substitution is complete so the hole's type reflects its
/// surrounding context.
fn finalize_holes(ctx: &mut InferCtx<'_>) {
    if ctx.holes.is_empty() {
        return;
    }
    let pending = std::mem::take(&mut ctx.holes);
    for hole in pending {
        let hole_ty = InferType::Var(hole.var).apply_type_subst(&ctx.subst);
        // `&mut ctx.env` and `&ctx.subst` are disjoint fields — the trial
        // unifications never touch `subst`.
        let fits = holes::hole_fits(&mut ctx.env, &ctx.subst, &hole_ty, ctx.interner);
        let name = ctx.interner.resolve(hole.name).to_string();
        ctx.errors.push(holes::hole_diagnostic(
            &name,
            &hole_ty,
            &fits,
            ctx.file_path.clone(),
            hole.span,
            ctx.interner,
        ));
    }
}

/// Resolve the final set of expression-instantiated type variables through the
/// completed substitution so static validation can reason about final ids.
fn resolve_instantiated_expr_vars(
    instantiated_expr_vars: &HashSet<TypeVarId>,
    subst: &TypeSubst,
) -> HashSet<TypeVarId> {
    instantiated_expr_vars
        .iter()
        .flat_map(|&var| InferType::Var(var).apply_type_subst(subst).free_vars())
        .collect()
}

/// Apply the final substitution to imported/module-member schemes.
///
/// Constraints are preserved so imported constrained functions enforce their
/// bounds at cross-module call sites (proposal 0174 D1). Native duplicate
/// dictionary symbols are handled downstream by marking emitted dictionary
/// definitions as internal/private.
fn resolve_module_member_schemes(
    module_member_schemes: HashMap<(Identifier, Identifier), Scheme>,
    subst: &TypeSubst,
) -> HashMap<(Identifier, Identifier), Scheme> {
    module_member_schemes
        .into_iter()
        .map(|(key, scheme)| {
            let resolved_type = scheme.infer_type.apply_type_subst(subst);
            let mut forall = resolved_type.free_vars().into_iter().collect::<Vec<_>>();
            forall.extend(scheme.index_predicate_vars());
            forall.sort_unstable();
            forall.dedup();
            (key, Scheme { forall, constraints: scheme.constraints, infer_type: resolved_type })
        })
        .collect()
}

/// The variables `scheme` leaves free, seen through `subst`. Each one may
/// stand for a type or for an effect row.
fn free_vars_through(scheme: &Scheme, subst: &TypeSubst) -> HashSet<TypeVarId> {
    scheme
        .free_vars()
        .into_iter()
        .flat_map(|var| match subst.get_row(var) {
            Some(row) => row.apply_row_subst(subst).free_row_vars(),
            None => InferType::Var(var).apply_type_subst(subst).free_vars(),
        })
        .collect()
}

/// Apply the final substitution to the records lowering reads, preserving
/// the strict-types rule that fallback-tainted vars are never generalized.
///
/// A scheme stays quantified over its own variables only. One it left free
/// belongs to an enclosing function, whose parameter a nested function
/// captures.
fn resolve_type_records(
    records: TypeRecords,
    subst: &TypeSubst,
    fallback_vars: &HashSet<TypeVarId>,
) -> TypeRecords {
    let binding_schemes = records
        .binding_schemes
        .into_iter()
        .map(|(id, scheme)| {
            let captured = free_vars_through(&scheme, subst);
            let resolved_type = scheme.infer_type.apply_type_subst(subst);
            let mut forall = resolved_type
                .free_vars()
                .into_iter()
                .filter(|v| !captured.contains(v) && !fallback_vars.contains(v))
                .collect::<Vec<_>>();
            forall.extend(scheme.index_predicate_vars());
            forall.sort_unstable();
            forall.dedup();
            (id, Scheme { forall, constraints: scheme.constraints, infer_type: resolved_type })
        })
        .collect();
    let handle_arms = records
        .handle_arms
        .into_iter()
        .map(|(id, arm)| {
            let resolve = |ty: &InferType| ty.apply_type_subst(subst);
            let arm = HandleArmTypes {
                params: arm.params.iter().map(resolve).collect(),
                state: arm.state.as_ref().map(resolve),
                resume: resolve(&arm.resume),
            };
            (id, arm)
        })
        .collect();
    let uses = records.uses.into_iter().map(|(id, use_)| (id, use_.resolve(subst))).collect();
    TypeRecords {
        binding_schemes,
        handle_arms,
        uses,
        imported_data: Vec::new(),
        accepted_mismatches: records.accepted_mismatches,
        effect_aliases: records.effect_aliases,
    }
}

/// Apply the final substitution to all recorded expression types.
fn resolve_expr_types(
    expr_types: HashMap<ExprId, InferType>,
    subst: &TypeSubst,
) -> HashMap<ExprId, InferType> {
    expr_types.into_iter().map(|(id, ty)| (id, ty.apply_type_subst(subst))).collect()
}

/// Apply the final substitution to accumulated class constraints, dropping
/// those a binding already discharged by quantifying them.
fn resolve_class_constraints(
    mut class_constraints: constraint::WantedConstraints,
    subst: &TypeSubst,
) -> constraint::WantedConstraints {
    apply_subst_to_wanted(&mut class_constraints, subst);
    class_constraints
}

/// Resolve every predicate in the tree against the final substitution.
///
/// Both halves matter: a scope's *givens* are matched syntactically against its
/// wanteds, so leaving either side unresolved would stop a context from
/// discharging the obligation it exists to discharge.
fn apply_subst_to_wanted(wanted: &mut constraint::WantedConstraints, subst: &TypeSubst) {
    for constraint in &mut wanted.simple {
        constraint.type_args =
            constraint.type_args.iter().map(|t| t.apply_type_subst(subst)).collect();
    }
    for implication in &mut wanted.implications {
        for given in &mut implication.givens {
            given.type_args = given.type_args.iter().map(|t| t.apply_type_subst(subst)).collect();
        }
        apply_subst_to_wanted(&mut implication.wanted, subst);
    }
}

/// Initialize the class environment and pre-resolve well-known class name
/// symbols for constraint emission in operators.
fn init_class_env(
    ctx: &mut InferCtx<'_>,
    class_env: Option<crate::types::class_env::ClassEnv>,
    interner: &Interner,
) {
    ctx.class_env = class_env;
    if let Some(ref env) = ctx.class_env {
        // Phase 1b Step 3: keys are ClassId now; project to the short name.
        for class_id in env.classes.keys() {
            let class_name = class_id.name;
            match interner.resolve(class_name) {
                "Eq" => ctx.class_sym_eq = Some(class_name),
                "Ord" => ctx.class_sym_ord = Some(class_name),
                "Num" => ctx.class_sym_num = Some(class_name),
                "Add" => ctx.class_sym_add = Some(class_name),
                "Semigroup" => ctx.class_sym_semigroup = Some(class_name),
                _ => {}
            }
        }
    }
}

/// What inference records for lowering beside each expression's type
/// (proposal 0213): each generalised binding's scheme, the types a handler
/// arm binds, the type arguments of each polymorphic use, and the data types
/// declared elsewhere.
#[derive(Debug, Clone, Default)]
pub struct TypeRecords {
    /// Each statement-level generalization site's scheme, keyed by
    /// [`Statement::binding_id`](crate::syntax::statement::Statement::binding_id):
    /// a nested function's own scheme, which a lookup by name may not find.
    pub binding_schemes: HashMap<ExprId, Scheme>,
    /// The types each handler arm binds, keyed by the arm body's id.
    pub handle_arms: HashMap<ExprId, HandleArmTypes>,
    /// Each use of a polymorphic name or effect operation, keyed by the
    /// identifier's, the member access's or the `perform`'s id. A `perform`
    /// has one even when its operation is monomorphic. A recursive
    /// call has no entry unless the function's signature is written in full:
    /// it is inferred at the function's own type.
    pub uses: HashMap<ExprId, SchemeUse>,
    /// The `data` declarations in scope from outside the program: its
    /// imports' and, in the REPL, earlier lines'.
    pub imported_data: Vec<Statement>,
    /// Where two types disagree and inference reported nothing, because one
    /// of them isn't fully known. Core's typed lint doesn't check these.
    pub accepted_mismatches: HashSet<Span>,
    /// The effect aliases in scope. A class's method signatures are written
    /// with them, since classes are collected first.
    pub effect_aliases: HashMap<Identifier, EffectExpr>,
}

/// The types one handler arm binds, at the instance of the operation's
/// signature inference gave the arm.
#[derive(Debug, Clone, PartialEq)]
pub struct HandleArmTypes {
    /// The operation's parameters.
    pub params: Vec<InferType>,
    /// The handler's state, for a handler with a parameter.
    pub state: Option<InferType>,
    /// `resume`'s type.
    pub resume: InferType,
}

/// One use of a polymorphic name: its scheme, and the type it was used at.
///
/// The scheme is here as well as the arguments because an imported name, a
/// module member and an effect operation have no binder in the unit to read
/// it from.
#[derive(Debug, Clone, PartialEq)]
pub struct SchemeUse {
    /// The scheme that was instantiated.
    pub scheme: Scheme,
    /// One argument for each of the scheme's quantifiers, in their order.
    pub args: Vec<TypeArg>,
}

/// What a use puts for one quantified variable: a type, or an effect row for
/// a variable that stands for the rest of a row.
#[derive(Debug, Clone, PartialEq)]
pub enum TypeArg {
    Type(InferType),
    Row(InferEffectRow),
}

impl SchemeUse {
    /// The use of `scheme` whose fresh variables are `mapping`, as
    /// [`Scheme::instantiate`] returned it.
    fn new(scheme: Scheme, mapping: &HashMap<TypeVarId, TypeVarId>) -> Self {
        let type_vars = scheme.infer_type.free_type_vars();
        let rows = scheme.infer_type.free_vars();
        let args = scheme
            .forall
            .iter()
            .map(|var| {
                let fresh = mapping[var];
                if rows.contains(var) && !type_vars.contains(var) {
                    TypeArg::Row(InferEffectRow::open_from_symbols([], fresh))
                } else {
                    TypeArg::Type(InferType::Var(fresh))
                }
            })
            .collect();
        Self { scheme, args }
    }

    /// This use with the final substitution applied.
    ///
    /// Only the variables the scheme leaves free are looked up in its type.
    /// Its own may come from another module's interface, where the same number
    /// means something else.
    fn resolve(mut self, subst: &TypeSubst) -> Self {
        let mut captured = TypeSubst::empty();
        for var in self.scheme.free_vars() {
            if let Some(row) = subst.get_row(var) {
                captured.insert_row(var, row.apply_row_subst(subst));
            } else {
                let ty = InferType::Var(var).apply_type_subst(subst);
                if ty != InferType::Var(var) {
                    captured.insert(var, ty);
                }
            }
        }
        if !captured.is_empty() {
            self.scheme.infer_type = self.scheme.infer_type.apply_type_subst(&captured);
        }
        for arg in &mut self.args {
            *arg = match arg {
                TypeArg::Type(ty) => TypeArg::Type(ty.apply_type_subst(subst)),
                TypeArg::Row(row) => TypeArg::Row(row.apply_row_subst(subst)),
            };
        }
        self
    }
}

#[derive(Debug)]
pub struct InferProgramResult {
    /// Final type environment after all constraints and substitutions are applied.
    pub type_env: TypeEnv,
    /// Non-fatal inference diagnostics collected during the pass.
    pub diagnostics: Vec<Diagnostic>,
    /// Inferred type for each recorded expression, keyed by parser-assigned `ExprId`.
    pub expr_types: HashMap<ExprId, InferType>,
    /// Inferred type schemes for public module members.
    ///
    /// Keyed by `(module_name, member_name)`. Includes both preloaded schemes
    /// from previously-compiled modules and newly-inferred schemes from the
    /// current module's `module { ... }` blocks.
    pub module_member_schemes: HashMap<(Identifier, Identifier), Scheme>,
    /// Total number of type/effect constraints generated during inference.
    pub constraint_count: usize,
    /// Type class constraints collected during inference (Proposal 0145, Step 3).
    ///
    /// Each entry records a `ClassName<Type>` constraint arising from operator
    /// usage or class method calls. Currently informational — Step 4 (solving)
    /// will resolve these against known instances.
    pub class_constraints: constraint::WantedConstraints,
    /// Type variables that were allocated as fallback after inference failures.
    /// Used by the static type validation pass to distinguish fallback vars
    /// from legitimately polymorphic vars in mono schemes.
    pub fallback_vars: HashSet<TypeVarId>,
    /// Type variables introduced by expression-site scheme instantiation after
    /// applying the final substitution.
    pub instantiated_expr_vars: HashSet<TypeVarId>,
    /// Resolved binding schemes: each top-level binding's type after applying
    /// the final substitution, with `forall` recomputed as
    /// `free_vars(resolved) - fallback_vars`. This is the authoritative source
    /// for the static type validation pass — `has_unresolved_vars()` on these
    /// schemes correctly identifies bindings with unresolved inference.
    pub resolved_binding_schemes: HashMap<Identifier, Scheme>,
    /// The types inference gives binders that AST-to-Core lowering needs and
    /// has no expression to read from, resolved (proposal 0213).
    pub records: TypeRecords,
    /// Per-call-site class-method dispatch resolution, keyed by the
    /// **function-position** `ExprId` (the identifier the user clicks
    /// on at `show(42)` is the function expression `show`). Populated
    /// from `propagate_resolved_class_call_effects` — the same
    /// resolution the type checker performs to emit class constraints
    /// and look up mangled `__tc_*` schemes is captured here so the LSP
    /// can route F12 to the matching `InstanceMethod` arm. Empty when
    /// no class methods were called in the program.
    pub class_method_dispatch: HashMap<ExprId, ClassDispatch>,
    /// The calls classified as calls to a class method, by the call's id.
    /// Lowering from evidence needs the method's predicate at each of them;
    /// one that raised none has nothing to dispatch with.
    pub class_method_calls: HashSet<ExprId>,
    /// Schemes of the unit's private module members, by (module, member).
    /// The VM reads a member's dictionary layout from its scheme, and a
    /// private member is in no interface.
    pub private_member_schemes: HashMap<(Identifier, Identifier), Scheme>,
}

/// Where a class-method call site dispatched to — enough to identify
/// the matching `instance` block by name and head type without keeping
/// a back-reference to the type checker's `InstanceDef`. Mirrors what
/// the LSP's [`crate::ast::type_infer::expression::calls`] dispatch
/// stores in [`ResolvedClassMethodCall`] plus the resolved head
/// identifier.
#[derive(Debug, Clone, Copy)]
pub struct ClassDispatch {
    pub class_name: Identifier,
    /// Head identifier of the first type argument of the matched
    /// instance — `Int` for `instance Show<Int>`, `Maybe` for
    /// `instance Show<Maybe<a>>`. Same notion as the private
    /// `ClassEnv::head_type_name` helper in
    /// `src/types/class_env.rs:684`.
    pub head_type_ctor: Identifier,
    pub method_name: Identifier,
}

/// Stable identifier for one expression node within a single inference run.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExprNodeId(pub u32);

/// The type variables an instance head names: its lowercase identifiers, as
/// instance-context instantiation reads them.
fn collect_head_type_variables(
    head: &crate::syntax::type_expr::TypeExpr,
    interner: &Interner,
    out: &mut HashMap<Identifier, ()>,
) {
    use crate::syntax::type_expr::TypeExpr;
    match head {
        TypeExpr::Named { name, args, .. } => {
            if args.is_empty()
                && interner.resolve(*name).chars().next().is_some_and(char::is_lowercase)
            {
                out.insert(*name, ());
            }
            for arg in args {
                collect_head_type_variables(arg, interner, out);
            }
        }
        TypeExpr::Tuple { elements, .. } => {
            for element in elements {
                collect_head_type_variables(element, interner, out);
            }
        }
        TypeExpr::Function { params, ret, .. } => {
            for param in params {
                collect_head_type_variables(param, interner, out);
            }
            collect_head_type_variables(ret, interner, out);
        }
    }
}

/// What function bodies record during inference for the checks that run once
/// a body is done: its early returns, and what the ambiguity check (E459)
/// needs to know about the rest of the program.
#[derive(Default)]
pub(super) struct BodyFacts {
    /// The `return` values seen in each function or lambda body being
    /// inferred, innermost last. A block's own type is its last value, so an
    /// early `return` in a nested block typed only that block; the function's
    /// return type is unified with each of these once its body is done.
    pub(super) return_frames: Vec<Vec<(InferType, Span)>>,
    /// Sites already reported as ambiguous (E459). A definition bound at a
    /// monotype leaves its predicates in the enclosing scope, so the
    /// definition around it judges them again.
    pub(super) reported_ambiguous: HashSet<(usize, usize, crate::types::class_id::ClassId)>,
    /// The types of the definitions bound at a monotype so far. Their
    /// variables are theirs, kept open for generalization (0.0.8 Phase 2), so
    /// an enclosing definition does not judge them ambiguous.
    pub(super) mono_definition_types: Vec<InferType>,
    /// Where each call whose argument count does not match its callee sits in
    /// the predicate list (`open_window().simple` at the call). Such a call is
    /// reported (E056) and its arguments aren't unified with the parameters, so
    /// a definition whose window holds one is not also judged for ambiguity.
    pub(super) arity_mismatches: Vec<usize>,
    /// The calls reported for their argument count: a body can be inferred
    /// more than once.
    pub(super) reported_arity: HashSet<Span>,
    /// How many parameters each function has whose type is still a variable,
    /// because its body comes later in its binding group.
    pub(super) placeholder_arity: HashMap<TypeVarId, usize>,
}
