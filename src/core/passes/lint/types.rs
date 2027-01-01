//! The value and effect rules of the typed lint (proposal 0213, rules 1 to 7
//! and 9 to 12).
//!
//! Works out the type of each expression from its parts,
//! and compares it with the type its surroundings need. Core at this point
//! says what each polymorphic name is used at, so nothing is inferred: a
//! disagreement is a bug in lowering or in what it was given, which both
//! backends would compile the same wrong way.
//!
//! Three holes are left on purpose, and counted in [`TypeCheck::unsolved`]: a
//! type variable inference left unsolved stands for any type, so does the type
//! of an expression Core doesn't record, and so does one inference let
//! disagree with its surroundings
//! ([`CoreProgram::accepted_mismatches`]).
//!
//! An effect row is a limit: a function may do less than its type says. The
//! effects of a function's code are those it performs and those of the
//! functions it calls, less what a handler around them handles.
//!
//! An `intrinsic fn` is its own primitive's signature, so a primitive with a
//! recorded type is trusted. The rest are the operators and literals lowering
//! writes itself, whose signatures are in `core::signatures`.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use super::{CoreLintError, CoreLintErrorKind as Rule, type_scope};
use crate::{
    core::{
        AssocTable, CoreBinder, CoreBinderId, CoreDef, CoreEffectRow, CoreExpr, CoreHandler,
        CorePat, CorePrimOp, CoreProgram, CoreTag, CoreType, CtorTable, DictTable, TypeComparison,
        TypeId, TypeTable,
        display::describe_types,
        signatures::Signature,
        type_of::{Effects, declared_primitive, lit_type, unknown_row},
    },
    diagnostics::position::Span,
    syntax::{Identifier, builtin_effects::PANIC, interner::Interner},
    types::{TypeVarId, kind::Kind},
};

/// What checking a program's types found.
#[derive(Debug, Default)]
pub struct TypeCheck {
    pub errors: Vec<CoreLintError>,
    /// For each definition that has any, how many of its comparisons held only
    /// because one side has an unknown type.
    pub unsolved: HashMap<Identifier, usize>,
}

/// An expression's type, or `None` when it has none to check: it doesn't
/// return to its place, or it is a module's name.
type Ty<'a> = Option<Cow<'a, CoreType>>;

/// A type Core doesn't record.
static UNKNOWN: CoreType = CoreType::UNKNOWN;

/// What the rules read of a program besides the code they check: a pass has
/// taken a definition out of its program when that definition is checked.
#[derive(Clone, Copy)]
pub struct TypeContext<'a> {
    pub types: &'a TypeTable,
    pub ctors: &'a CtorTable,
    pub dicts: &'a DictTable,
    pub assocs: &'a AssocTable,
    pub operations: &'a HashMap<(Identifier, Identifier), CoreType>,
    pub primitives: &'a HashMap<CorePrimOp, Option<CoreType>>,
    pub accepted_mismatches: &'a HashSet<Span>,
}

impl<'a> TypeContext<'a> {
    pub fn of(program: &'a CoreProgram) -> Self {
        Self {
            types: &program.types,
            ctors: &program.ctors,
            dicts: &program.dicts,
            assocs: &program.assocs,
            operations: &program.operations,
            primitives: &program.primitives,
            accepted_mismatches: &program.accepted_mismatches,
        }
    }
}

/// The types of a program's definitions, by binder and by name.
#[derive(Debug, Default)]
pub struct Globals {
    binders: Vec<Option<TypeId>>,
    /// For a use that isn't resolved to a binder: dictionaries are defined
    /// after names are resolved.
    names: HashMap<Identifier, TypeId>,
}

impl Globals {
    pub fn of(defs: &[CoreDef]) -> Self {
        let mut globals = Self::default();
        for def in defs {
            let index = def.binder.id.0 as usize;
            if globals.binders.len() <= index {
                globals.binders.resize(index + 1, None);
            }
            globals.binders[index] = def.binder.ty;
            if let Some(ty) = def.binder.ty.filter(|_| !def.is_anonymous) {
                globals.names.insert(def.name, ty);
            }
        }
        globals
    }

    pub fn binder(&self, id: CoreBinderId) -> Option<TypeId> {
        self.binders.get(id.0 as usize).copied().flatten()
    }

    pub fn named(&self, name: Identifier) -> Option<TypeId> {
        self.names.get(&name).copied()
    }
}

/// Whether this build runs the rules. Every build does, since both backends
/// would compile what they find the same wrong way. `FLUX_CORE_TYPES=0` opts
/// out, for when a rule itself is wrong and is blocking a build.
pub fn gate() -> bool {
    std::env::var("FLUX_CORE_TYPES").as_deref() != Ok("0")
}

/// Checks every definition of `program`, whose types are still in it.
/// `interner` names what an error is about.
pub fn check_types(program: &CoreProgram, interner: Option<&Interner>) -> TypeCheck {
    let unnamed = Interner::new();
    let globals = Globals::of(&program.defs);
    let mut checker =
        Checker::new(TypeContext::of(program), &globals, interner.unwrap_or(&unnamed));
    let mut unsolved = HashMap::new();
    for def in &program.defs {
        checker.definition(def, &def.expr);
        let count = std::mem::take(&mut checker.unsolved);
        if count > 0 {
            *unsolved.entry(def.name).or_default() += count;
        }
    }
    TypeCheck { errors: checker.errors, unsolved }
}

/// Checks `expr` as the body of `def`, which a pass has taken it out of.
/// `quantified` is the type variables its `TyLam`s bound before the pass
/// ([`type_scope`]).
pub fn check_definition(
    def: &CoreDef,
    expr: &CoreExpr,
    context: TypeContext<'_>,
    globals: &Globals,
    quantified: &type_scope::Quantified,
    interner: Option<&Interner>,
) -> Vec<CoreLintError> {
    let unnamed = Interner::new();
    let mut checker = Checker::new(context, globals, interner.unwrap_or(&unnamed));
    checker.definition(def, expr);
    let mut errors = checker.errors;
    errors.extend(type_scope::escaped(expr, quantified, context.types).into_iter().map(|var| {
        let message = format!("a type names the type variable {var}, which nothing binds there");
        CoreLintError { kind: Rule::EscapedTypeVar, message, def_name: Some(def.name) }
    }));
    errors
}

struct Checker<'a> {
    program: TypeContext<'a>,
    interner: &'a Interner,
    panic: Option<Identifier>,
    /// The type of each local binder in scope, by its id.
    binders: Vec<Option<TypeId>>,
    /// What each binder in scope replaced in `binders`, to put back when it
    /// leaves. A pass can copy a binder under itself, at another type.
    shadowed: Vec<(CoreBinderId, Option<TypeId>)>,
    globals: &'a Globals,
    /// The type variables the enclosing `TyLam`s bind.
    rigid: Vec<(TypeVarId, &'a Kind)>,
    /// The effects of the code being checked in each enclosing function, and
    /// in each handler's body. The first is code outside any function, which
    /// no row limits.
    effects: Vec<Effects>,
    /// The result type of each enclosing function, for `return`.
    results: Vec<Option<&'a CoreType>>,
    /// Whether inference let the expression being checked disagree with its
    /// surroundings.
    accepted: bool,
    errors: Vec<CoreLintError>,
    /// The current definition's count for [`TypeCheck::unsolved`].
    unsolved: usize,
}

impl<'a> Checker<'a> {
    fn new(program: TypeContext<'a>, globals: &'a Globals, interner: &'a Interner) -> Self {
        Self {
            program,
            interner,
            panic: interner.lookup(PANIC),
            binders: Vec::new(),
            shadowed: Vec::new(),
            globals,
            rigid: Vec::new(),
            effects: vec![Effects::default()],
            results: Vec::new(),
            accepted: false,
            errors: Vec::new(),
            unsolved: 0,
        }
    }

    fn definition(&mut self, def: &CoreDef, expr: &'a CoreExpr) {
        let already = self.errors.len();
        self.binding(&def.binder, expr);
        for error in &mut self.errors[already..] {
            error.def_name = Some(def.name);
        }
    }

    fn bind(&mut self, binder: &CoreBinder) {
        let index = binder.id.0 as usize;
        if self.binders.len() <= index {
            self.binders.resize(index + 1, None);
        }
        self.shadowed.push((binder.id, self.binders[index]));
        self.binders[index] = binder.ty;
    }

    /// Runs `check`, then ends the scope of each binder it bound.
    fn scoped<R>(&mut self, check: impl FnOnce(&mut Self) -> R) -> R {
        let outer = self.shadowed.len();
        let result = check(self);
        for (id, ty) in self.shadowed.drain(outer..).rev() {
            self.binders[id.0 as usize] = ty;
        }
        result
    }

    fn bound(&self, id: CoreBinderId) -> Option<&'a CoreType> {
        let index = id.0 as usize;
        let local = self.binders.get(index).copied().flatten();
        let ty = local.or_else(|| self.globals.binder(id))?;
        Some(self.program.types.get(ty))
    }

    /// `ty`, or what it reduces to when it is an associated type.
    fn reduced<'t>(&self, ty: &'t CoreType) -> Cow<'t, CoreType> {
        match ty {
            CoreType::Assoc(class, name, args) => self
                .program
                .assocs
                .reduce(*class, *name, args)
                .map_or(Cow::Borrowed(ty), Cow::Owned),
            _ => Cow::Borrowed(ty),
        }
    }

    fn is_rigid(&self, var: TypeVarId) -> bool {
        self.rigid.iter().any(|(rigid, _)| *rigid == var)
    }

    /// Whether `ty` could be any type.
    fn is_unknown(&self, ty: &CoreType) -> bool {
        match ty {
            CoreType::Var(var) => !self.is_rigid(*var),
            CoreType::App(head, _) => self.is_unknown(head),
            CoreType::Assoc(_, _, args) => {
                args.iter().flat_map(CoreType::free_type_vars).any(|var| !self.is_rigid(var))
            }
            _ => false,
        }
    }

    /// Whether `ty` can be an argument of kind `kind`. A data type's arity
    /// isn't recorded where it is used, nor the kind of a variable inference
    /// left unsolved, so those are allowed.
    fn has_kind(&self, ty: &CoreType, kind: &Kind) -> bool {
        match ty {
            CoreType::Var(var) => {
                let rigid = self.rigid.iter().rev().find(|(rigid, _)| rigid == var);
                rigid.is_none_or(|(_, own)| (**own == Kind::Effect) == (*kind == Kind::Effect))
            }
            CoreType::Row(_) => *kind == Kind::Effect,
            CoreType::Con(_) => matches!(kind, Kind::Arrow(..)),
            CoreType::Adt(..) | CoreType::App(..) => *kind != Kind::Effect,
            _ => *kind == Kind::Type,
        }
    }

    // ── Reporting ────────────────────────────────────────────────────────────

    /// Reports an error at the expression being checked.
    fn report(&mut self, kind: Rule, message: String) {
        if self.accepted {
            self.unsolved += 1;
            return;
        }
        self.errors.push(CoreLintError { kind, message, def_name: None });
    }

    fn name(&self, name: Identifier) -> &'a str {
        self.interner.try_resolve(name).unwrap_or("?")
    }

    /// The rule broken by using a value of type `found` as an `expected`,
    /// where `rule` is the one for values.
    fn broken(&mut self, rule: Rule, found: &CoreType, expected: &CoreType) -> Option<Rule> {
        let rigid = &self.rigid;
        let is_rigid = |var| rigid.iter().any(|(rigid, _)| *rigid == var);
        let mut comparison = TypeComparison::new(self.program.assocs, &is_rigid);
        comparison.unlisted = self.panic;
        if comparison.fits(found, expected) {
            self.unsolved += usize::from(comparison.used_unsolved);
            return None;
        }
        Some(if comparison.same(found, expected) { Rule::EffectMismatch } else { rule })
    }

    /// Reports `rule`, or the effect rules, unless a value of type `found` can
    /// be used as an `expected`. `what` says which value it is.
    fn expect(
        &mut self,
        rule: Rule,
        found: &Ty<'_>,
        expected: &CoreType,
        what: impl FnOnce(&Self) -> String,
    ) {
        let Some(found) = found else {
            return;
        };
        if let Some(rule) = self.broken(rule, found, expected) {
            let what = what(self);
            let [found, expected] = describe_types([found, expected], self.interner);
            self.report(rule, format!("{what} is `{found}`, but `{expected}` is needed"));
        }
    }

    /// Checks `args` against `params`, one each.
    fn arguments(
        &mut self,
        rule: Rule,
        args: &'a [CoreExpr],
        params: &[CoreType],
        callee: impl Fn(&Self) -> String,
    ) {
        let found: Vec<_> = args.iter().map(|arg| self.expr(arg)).collect();
        self.given(rule, &found, params, callee);
    }

    /// Checks values of the types `found` against `params`, one each.
    fn given(
        &mut self,
        rule: Rule,
        found: &[Ty<'_>],
        params: &[CoreType],
        callee: impl Fn(&Self) -> String,
    ) {
        if found.len() != params.len() {
            let message =
                format!("{} takes {} values, not {}", callee(self), params.len(), found.len());
            return self.report(rule, message);
        }
        for (index, (found, param)) in found.iter().zip(params).enumerate() {
            self.expect(rule, found, param, |this| {
                format!("value {} of {}", index + 1, callee(this))
            });
        }
    }

    // ── Expressions ──────────────────────────────────────────────────────────

    fn expr(&mut self, expr: &'a CoreExpr) -> Ty<'a> {
        let accepted = self.program.accepted_mismatches.contains(&expr.span());
        self.leniently(accepted, |this| this.checked(expr, accepted))
    }

    /// Runs `check` on an expression whose own errors count for nothing when
    /// `accepted`.
    fn leniently<R>(&mut self, accepted: bool, check: impl FnOnce(&mut Self) -> R) -> R {
        let outer = std::mem::replace(&mut self.accepted, accepted);
        let result = check(self);
        self.accepted = outer;
        result
    }

    fn checked(&mut self, expr: &'a CoreExpr, accepted: bool) -> Ty<'a> {
        let ty = self.scoped(|this| this.type_of(expr));
        if accepted { ty.map(|_| Cow::Borrowed(&UNKNOWN)) } else { ty }
    }

    fn type_of(&mut self, expr: &'a CoreExpr) -> Ty<'a> {
        match expr {
            CoreExpr::Var { var, .. } => {
                let ty = match var.binder {
                    Some(id) => self.bound(id),
                    None => self.globals.named(var.name).map(|ty| self.program.types.get(ty)),
                };
                Some(Cow::Borrowed(ty.unwrap_or(&UNKNOWN)))
            }
            CoreExpr::Lit(lit, _) => Some(Cow::Owned(lit_type(lit))),
            CoreExpr::Lam { params, result_ty, body, .. } => {
                Some(Cow::Owned(self.lambda(params, result_ty.as_ref(), body)))
            }
            CoreExpr::App { func, args, .. } => self.call(func, args),
            CoreExpr::Let { var, rhs, body, .. } => {
                self.binding(var, rhs);
                self.bind(var);
                self.expr(body)
            }
            CoreExpr::LetRec { var, rhs, body, .. } => {
                self.bind(var);
                self.binding(var, rhs);
                self.expr(body)
            }
            CoreExpr::LetRecGroup { bindings, body, .. } => {
                bindings.iter().for_each(|(var, _)| self.bind(var));
                bindings.iter().for_each(|(var, rhs)| self.binding(var, rhs));
                self.expr(body)
            }
            CoreExpr::Case { scrutinee, alts, join_ty, .. } => {
                let scrutinee = self.expr(scrutinee);
                let mut result = join_ty.as_ref().map(Cow::Borrowed);
                let mut yields = false;
                for alt in alts {
                    let found = self.scoped(|this| {
                        this.pattern(&alt.pat, scrutinee.as_deref());
                        if let Some(guard) = &alt.guard {
                            let guard = this.expr(guard);
                            this.expect(Rule::AlternativeMismatch, &guard, &CoreType::Bool, |_| {
                                "a guard".to_string()
                            });
                        }
                        this.expr(&alt.rhs)
                    });
                    yields |= found.is_some();
                    match &result {
                        Some(expected) => {
                            self.expect(Rule::AlternativeMismatch, &found, expected, |_| {
                                "an alternative".to_string()
                            });
                        }
                        None => result = found,
                    }
                }
                // The type recorded for a `match` that always returns early
                // is of a value nobody gets.
                result.filter(|_| yields)
            }
            CoreExpr::Con { fields, .. } => {
                fields.iter().for_each(|field| drop(self.expr(field)));
                Some(Cow::Borrowed(&UNKNOWN))
            }
            CoreExpr::PrimOp { op, args, .. } => self.primitive(*op, args),
            CoreExpr::MemberAccess { .. } => Some(Cow::Borrowed(&UNKNOWN)),
            CoreExpr::TupleField { object, index, .. } => self.field(object, *index),
            CoreExpr::Return { value, .. } => {
                let found = self.expr(value);
                if let Some(Some(expected)) = self.results.last().copied() {
                    self.expect(Rule::BindingMismatch, &found, expected, |_| {
                        "a returned value".to_string()
                    });
                }
                None
            }
            CoreExpr::Perform { effect, operation, args, .. } => {
                self.perform(*effect, *operation, &[], args)
            }
            CoreExpr::Handle { body, effect, parameter, handlers, .. } => {
                self.handle(body, *effect, parameter.as_deref(), handlers, None)
            }
            CoreExpr::TyLam { vars, expr, .. } => {
                let outer = self.rigid.len();
                self.rigid.extend(vars.iter().map(|(var, kind)| (*var, kind)));
                let body = self.expr(expr);
                self.rigid.truncate(outer);
                let body = body.map_or(UNKNOWN.clone(), Cow::into_owned);
                Some(Cow::Owned(CoreType::Forall(vars.clone(), Box::new(body))))
            }
            CoreExpr::TyApp { expr, tys, .. } => {
                if let CoreExpr::Perform { effect, operation, args, .. } = expr.as_ref() {
                    return self.perform(*effect, *operation, tys, args);
                }
                let polymorphic = self.expr(expr)?;
                Some(Cow::Owned(self.instantiate(&polymorphic, tys)))
            }
            // A pass moved what inference accepted: what this wraps is
            // checked on its own, as an accepted span is.
            CoreExpr::Typed { expr, ty: TypeId::UNKNOWN, .. } => {
                let ty = self.leniently(true, |this| this.checked(expr, true));
                self.unsolved += 1;
                ty
            }
            CoreExpr::Typed { expr, ty, .. } => {
                let ty = self.program.types.get(*ty);
                self.recorded(expr, ty);
                Some(Cow::Borrowed(ty))
            }
        }
    }

    /// Checks `expr`, which Core records as having the type `ty`, and returns
    /// its own type where that can say more.
    fn recorded(&mut self, expr: &'a CoreExpr, ty: &'a CoreType) -> Ty<'a> {
        let found = match expr {
            CoreExpr::Con { tag, fields, .. } => {
                self.constructor(tag, fields, ty);
                return None;
            }
            CoreExpr::PrimOp { op, args, .. } => {
                self.recorded_primitive(*op, args, ty);
                return None;
            }
            CoreExpr::MemberAccess { .. } => return None,
            CoreExpr::Var { var, .. } if var.binder.is_none() => {
                self.global(var.name, ty);
                return None;
            }
            CoreExpr::Handle { body, effect, parameter, handlers, .. } => {
                self.handle(body, *effect, parameter.as_deref(), handlers, Some(ty))
            }
            expr => self.expr(expr),
        };
        self.expect(Rule::RecordedTypeMismatch, &found, ty, |this| match name_of(expr) {
            Some(name) => format!("`{}`", this.name(name)),
            None => "an expression".to_string(),
        });
        found
    }

    /// Rule 1 for a name used at `ty` that isn't resolved to a binder. One
    /// this program defines all the same is a dictionary or an instance's
    /// method, and generated code passes it no type arguments.
    fn global(&mut self, name: Identifier, ty: &CoreType) {
        let Some(defined) = self.globals.named(name) else {
            return;
        };
        let defined = self.program.types.get(defined);
        let instance = match (defined, ty) {
            (CoreType::Forall(vars, body), used) if !matches!(used, CoreType::Forall(..)) => {
                let bound = vars.iter().map(|(var, _)| *var).collect();
                let mut args = HashMap::new();
                body.match_instance(used, &bound, &mut args);
                for (var, _) in vars {
                    args.entry(*var).or_insert_with(|| UNKNOWN.clone());
                }
                Cow::Owned(body.substitute(&args))
            }
            _ => Cow::Borrowed(defined),
        };
        self.expect(Rule::RecordedTypeMismatch, &Some(instance), ty, |this| {
            format!("`{}`", this.name(name))
        });
    }

    fn lambda(
        &mut self,
        params: &[CoreBinder],
        result_ty: Option<&'a CoreType>,
        body: &'a CoreExpr,
    ) -> CoreType {
        params.iter().for_each(|param| self.bind(param));
        self.results.push(result_ty);
        self.effects.push(Effects::default());
        let found = self.expr(body);
        let row = self.row_of_body();
        self.results.pop();
        let result = match result_ty {
            Some(expected) => {
                self.expect(Rule::BindingMismatch, &found, expected, |_| {
                    "a function's body".to_string()
                });
                expected.clone()
            }
            None => found.map_or(UNKNOWN.clone(), Cow::into_owned),
        };
        let params =
            params.iter().map(|param| self.bound(param.id).unwrap_or(&UNKNOWN).clone()).collect();
        CoreType::Function(params, row, Box::new(result))
    }

    /// Rule 9: the row of the function whose body was just checked.
    fn row_of_body(&mut self) -> CoreEffectRow {
        let Effects { labels, tails } = self.effects.pop().unwrap_or_default();
        let (rigid, unsolved): (Vec<_>, Vec<_>) =
            tails.into_iter().partition(|tail| self.is_rigid(*tail));
        if rigid.len() > 1 {
            let rows: Vec<_> = rigid
                .iter()
                .map(|tail| CoreType::Row(CoreEffectRow::new([], Some(*tail))))
                .collect();
            let [rows] = describe_types([&CoreType::Tuple(rows)], self.interner);
            let message = format!("a function's body performs all of `{rows}`, and no row can");
            self.report(Rule::EffectMismatch, message);
        }
        CoreEffectRow::new(labels, rigid.first().or(unsolved.first()).copied())
    }

    /// Adds the effects of calling a function of row `row`.
    fn performs(&mut self, row: &CoreEffectRow) {
        if let Some(effects) = self.effects.last_mut() {
            effects.add_row(row);
        }
    }

    /// Rule 2: a call gives each parameter an argument of its type.
    fn call(&mut self, func: &'a CoreExpr, args: &'a [CoreExpr]) -> Ty<'a> {
        let callee = |this: &Self| match name_of(func) {
            Some(name) => format!("a call to `{}`", this.name(name)),
            None => "a call".to_string(),
        };
        // The type recorded for a callee can allow all that the caller does,
        // where inference didn't know the callee yet. Its own type is exact.
        let mut own_row = None;
        let found = match func {
            CoreExpr::Typed { expr, ty, .. } if *ty != TypeId::UNKNOWN => {
                let ty = self.program.types.get(*ty);
                if let Some(CoreType::Function(_, row, _)) = self.recorded(expr, ty).as_deref() {
                    own_row = Some(row.clone());
                }
                Cow::Borrowed(ty)
            }
            func => self.expr(func)?,
        };
        let function = self.reduced(&found).into_owned();
        match &function {
            CoreType::Function(params, row, result) => {
                self.arguments(Rule::CallMismatch, args, params, callee);
                self.performs(own_row.as_ref().unwrap_or(row));
                Some(Cow::Owned(result.as_ref().clone()))
            }
            other => {
                args.iter().for_each(|arg| drop(self.expr(arg)));
                if self.is_unknown(other) {
                    self.unsolved += 1;
                    self.performs(&unknown_row());
                } else {
                    let [other] = describe_types([other], self.interner);
                    let message = format!("{} calls a `{other}`", callee(self));
                    self.report(Rule::CallMismatch, message);
                }
                Some(Cow::Borrowed(&UNKNOWN))
            }
        }
    }

    /// Rule 3: `polymorphic` at the types `tys`, one of its kind for each
    /// variable.
    fn instantiate(&mut self, polymorphic: &CoreType, tys: &[CoreType]) -> CoreType {
        let CoreType::Forall(vars, body) = polymorphic else {
            if !self.is_unknown(polymorphic) {
                let [ty] = describe_types([polymorphic], self.interner);
                self.report(Rule::TypeArgMismatch, format!("a `{ty}` is given type arguments"));
            }
            return UNKNOWN.clone();
        };
        if vars.len() != tys.len() {
            let [ty] = describe_types([polymorphic], self.interner);
            let message = format!("a `{ty}` is given {} type arguments", tys.len());
            self.report(Rule::TypeArgMismatch, message);
            return UNKNOWN.clone();
        }
        for ((_, kind), ty) in vars.iter().zip(tys) {
            if !self.has_kind(ty, kind) {
                let [ty] = describe_types([ty], self.interner);
                let message = format!("the type argument `{ty}` doesn't have the kind {kind:?}");
                self.report(Rule::TypeArgMismatch, message);
            }
        }
        let args = vars.iter().map(|(var, _)| *var).zip(tys.iter().cloned()).collect();
        body.substitute(&args)
    }

    /// Rule 4: what `var` is bound to has its type.
    fn binding(&mut self, var: &CoreBinder, value: &'a CoreExpr) {
        let found = self.expr(value);
        let expected = var.ty.map_or(&UNKNOWN, |ty| self.program.types.get(ty));
        self.expect(Rule::BindingMismatch, &found, expected, |this| {
            format!("what `{}` is bound to", this.name(var.name))
        });
    }

    /// Rule 5: `pat` binds each part of a value of type `ty` to a variable of
    /// the part's type. A pattern no value of `ty` can match is allowed, as
    /// inference allows it (`[h | t]` on an array): its variables have no
    /// value to disagree with.
    fn pattern(&mut self, pat: &CorePat, ty: Option<&CoreType>) {
        match pat {
            CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
            CorePat::Var(binder) => {
                self.bind(binder);
                if let (Some(ty), Some(expected)) = (ty, self.bound(binder.id)) {
                    let found = Some(Cow::Borrowed(ty));
                    self.expect(Rule::AlternativeMismatch, &found, expected, |this| {
                        format!("what the pattern `{}` matches", this.name(binder.name))
                    });
                }
            }
            CorePat::Con { tag, fields } => {
                let types = ty.and_then(|ty| self.constructor_fields(tag, &self.reduced(ty)));
                self.patterns(fields, types);
            }
            CorePat::Tuple(fields) => {
                let types = ty.and_then(|ty| match self.reduced(ty).as_ref() {
                    CoreType::Tuple(types) => Some(types.clone()),
                    _ => None,
                });
                self.patterns(fields, types);
            }
        }
    }

    fn patterns(&mut self, pats: &[CorePat], types: Option<Vec<CoreType>>) {
        let types = types.filter(|types| types.len() == pats.len());
        for (index, pat) in pats.iter().enumerate() {
            self.pattern(pat, types.as_ref().map(|types| &types[index]));
        }
    }

    // ── Constructors, primitives and dictionaries ────────────────────────────

    /// The types of `tag`'s fields in a value of type `ty`, or `None` when
    /// `ty` has no such constructor.
    fn constructor_fields(&self, tag: &CoreTag, ty: &CoreType) -> Option<Vec<CoreType>> {
        Some(match (tag, ty) {
            (CoreTag::None, CoreType::Option(_)) | (CoreTag::Nil, CoreType::List(_)) => Vec::new(),
            (CoreTag::Some, CoreType::Option(value)) => vec![value.as_ref().clone()],
            (CoreTag::Left, CoreType::Either(value, _))
            | (CoreTag::Right, CoreType::Either(_, value)) => vec![value.as_ref().clone()],
            (CoreTag::Cons, CoreType::List(head)) => vec![head.as_ref().clone(), ty.clone()],
            (CoreTag::Named(name), ty) => return self.program.ctors.fields_at(*name, ty),
            _ => return None,
        })
    }

    /// Rule 6 for a constructor: its fields have the types they have in `ty`.
    fn constructor(&mut self, tag: &CoreTag, fields: &'a [CoreExpr], ty: &CoreType) {
        let ty = self.reduced(ty);
        let what = |this: &Self| match tag {
            CoreTag::Named(name) => format!("the constructor `{}`", this.name(*name)),
            tag => format!("the constructor `{tag:?}`"),
        };
        match self.constructor_fields(tag, &ty) {
            Some(types) => self.arguments(Rule::ConstructorMismatch, fields, &types, what),
            None => {
                fields.iter().for_each(|field| drop(self.expr(field)));
                // Without a declaration here, or with two that disagree,
                // there is nothing to check it against.
                let undeclared = matches!(tag, CoreTag::Named(_));
                if undeclared || self.is_unknown(&ty) {
                    self.unsolved += 1;
                } else {
                    let what = what(self);
                    let [ty] = describe_types([ty.as_ref()], self.interner);
                    let message = format!("{what} builds a `{ty}`, which has no such constructor");
                    self.report(Rule::ConstructorMismatch, message);
                }
            }
        }
    }

    /// Rule 6 for a primitive whose type Core records: a collection's literal
    /// or a dictionary, whose parts it determines, or an intrinsic, whose
    /// declaration it is.
    fn recorded_primitive(&mut self, op: CorePrimOp, args: &'a [CoreExpr], ty: &CoreType) {
        let ty = self.reduced(ty);
        let parts = match (op, ty.as_ref()) {
            (CorePrimOp::MakeList, CoreType::List(elem))
            | (CorePrimOp::MakeArray, CoreType::Array(elem)) => {
                Some(vec![elem.as_ref().clone(); args.len()])
            }
            (CorePrimOp::MakeHash, CoreType::Map(key, value)) => Some(
                [key, value]
                    .into_iter()
                    .cycle()
                    .take(args.len())
                    .map(|ty| ty.as_ref().clone())
                    .collect(),
            ),
            (CorePrimOp::MakeTuple, CoreType::Dict(..)) => self.program.dicts.fields_at(&ty),
            _ => return self.declared_primitive(op, args, &ty),
        };
        match parts {
            Some(parts) => {
                self.arguments(Rule::PrimOpMismatch, args, &parts, |_| format!("`{op:?}`"));
            }
            None => args.iter().for_each(|arg| drop(self.expr(arg))),
        }
    }

    /// Rules 6 and 9 for a primitive that was a call to an `intrinsic fn` and
    /// returns a `result`.
    fn declared_primitive(&mut self, op: CorePrimOp, args: &'a [CoreExpr], result: &CoreType) {
        let found: Vec<_> = args.iter().map(|arg| self.expr(arg)).collect();
        let types = found.iter().map(Option::as_deref);
        if let Some((params, row)) = declared_primitive(self.program.primitives, op, result, types)
        {
            self.given(Rule::PrimOpMismatch, &found, &params, |_| format!("`{op:?}`"));
            self.performs(&row);
        }
    }

    /// Rule 6 for a primitive lowering writes itself.
    fn primitive(&mut self, op: CorePrimOp, args: &'a [CoreExpr]) -> Ty<'a> {
        let known = |ty: Ty<'a>| ty.unwrap_or(Cow::Borrowed(&UNKNOWN));
        let what = |_: &Self| format!("`{op:?}`");
        match Signature::of(op) {
            Some(Signature::Fixed { param, result }) => {
                let params = vec![param; args.len()];
                self.arguments(Rule::PrimOpMismatch, args, &params, what);
                Some(Cow::Owned(result))
            }
            Some(Signature::Same { result }) => {
                let found: Vec<_> = args.iter().map(|arg| self.expr(arg)).collect();
                // The first operand whose type is known says what the rest
                // must be.
                let operand = found
                    .iter()
                    .flatten()
                    .find(|ty| !self.is_unknown(ty))
                    .cloned()
                    .unwrap_or(Cow::Borrowed(&UNKNOWN));
                for found in &found {
                    self.expect(Rule::PrimOpMismatch, found, &operand, |this| {
                        format!("an operand of {}", what(this))
                    });
                }
                Some(result.map_or(operand, Cow::Owned))
            }
            Some(Signature::Tuple) => {
                let elems = args.iter().map(|arg| known(self.expr(arg)).into_owned()).collect();
                Some(Cow::Owned(CoreType::Tuple(elems)))
            }
            Some(Signature::Index) => {
                let found: Vec<_> = args.iter().map(|arg| known(self.expr(arg))).collect();
                Some(Cow::Owned(self.index(&found)))
            }
            Some(Signature::Any { result }) => {
                args.iter().for_each(|arg| drop(self.expr(arg)));
                Some(Cow::Owned(result))
            }
            None => {
                args.iter().for_each(|arg| drop(self.expr(arg)));
                self.unsolved += 1;
                Some(Cow::Borrowed(&UNKNOWN))
            }
        }
    }

    /// `collection[index]`, an option of what the collection holds. Inference
    /// doesn't check the index (a wrong one is `None`), and gives a tuple's
    /// element the type at a literal index, so only the result is known.
    fn index(&mut self, args: &[Cow<'_, CoreType>]) -> CoreType {
        let element = args.first().and_then(|collection| match self.reduced(collection).as_ref() {
            CoreType::Array(elem) | CoreType::List(elem) => Some(elem.as_ref().clone()),
            CoreType::Map(_, value) => Some(value.as_ref().clone()),
            _ => None,
        });
        CoreType::Option(Box::new(element.unwrap_or_else(|| UNKNOWN.clone())))
    }

    /// Rule 6 for a field of a tuple or a dictionary.
    fn field(&mut self, object: &'a CoreExpr, index: usize) -> Ty<'a> {
        let object = self.expr(object)?;
        let object = self.reduced(&object);
        let field = match object.as_ref() {
            CoreType::Tuple(elems) => elems.get(index).cloned(),
            CoreType::Dict(..) => self
                .program
                .dicts
                .fields_at(&object)
                .and_then(|fields| fields.into_iter().nth(index)),
            other if self.is_unknown(other) => {
                self.unsolved += 1;
                return Some(Cow::Borrowed(&UNKNOWN));
            }
            _ => None,
        };
        if field.is_none() {
            let [object] = describe_types([object.as_ref()], self.interner);
            self.report(Rule::PrimOpMismatch, format!("a `{object}` has no field {index}"));
        }
        Some(field.map_or(Cow::Borrowed(&UNKNOWN), Cow::Owned))
    }

    // ── Effects ──────────────────────────────────────────────────────────────

    /// Rule 7: an operation's arguments, at the types `tys`, and its result.
    fn perform(
        &mut self,
        effect: Identifier,
        operation: Identifier,
        tys: &[CoreType],
        args: &'a [CoreExpr],
    ) -> Ty<'a> {
        let signature = self.program.operations.get(&(effect, operation));
        let signature = match signature {
            Some(polymorphic @ CoreType::Forall(..)) => self.instantiate(polymorphic, tys),
            Some(signature) => signature.clone(),
            None => UNKNOWN.clone(),
        };
        self.performs(&CoreEffectRow::new([effect], None));
        let CoreType::Function(params, _, result) = signature else {
            args.iter().for_each(|arg| drop(self.expr(arg)));
            self.unsolved += 1;
            return Some(Cow::Borrowed(&UNKNOWN));
        };
        self.arguments(Rule::OperationMismatch, args, &params, |this| {
            format!("the operation `{}.{}`", this.name(effect), this.name(operation))
        });
        Some(Cow::Owned(*result))
    }

    /// Rule 7 for a handler, whose value has the type `ty` if Core records
    /// one: its body and each clause give that value, and each clause takes
    /// what the operation passes and resumes with what it returns.
    fn handle(
        &mut self,
        body: &'a CoreExpr,
        effect: Identifier,
        parameter: Option<&'a CoreExpr>,
        handlers: &'a [CoreHandler],
        ty: Option<&'a CoreType>,
    ) -> Ty<'a> {
        let state = parameter.map(|parameter| self.expr(parameter));
        self.effects.push(Effects::default());
        let body = self.expr(body);
        let mut effects = self.effects.pop().unwrap_or_default();
        effects.handled(effect);
        if let Some(around) = self.effects.last_mut() {
            around.add(&effects);
        }
        let result = ty.map(Cow::Borrowed).or_else(|| body.clone());
        let result = result.unwrap_or(Cow::Borrowed(&UNKNOWN));
        self.expect(Rule::OperationMismatch, &body, &result, |this| {
            format!("the body of a handler of `{}`", this.name(effect))
        });
        for handler in handlers {
            self.scoped(|this| this.clause(handler, effect, state.as_ref(), &result));
        }
        Some(result)
    }

    fn clause(
        &mut self,
        handler: &'a CoreHandler,
        effect: Identifier,
        state: Option<&Ty<'a>>,
        result: &CoreType,
    ) {
        let name = |this: &Self| {
            format!("the clause of `{}.{}`", this.name(effect), this.name(handler.operation))
        };
        handler.params.iter().for_each(|param| self.bind(param));
        self.bind(&handler.resume);
        if let (Some(binder), Some(found)) = (&handler.state, state) {
            self.bind(binder);
            let expected = self.bound(binder.id).unwrap_or(&UNKNOWN);
            self.expect(Rule::OperationMismatch, found, expected, |this| {
                format!("the state given to {}", name(this))
            });
        }
        // The variables of a polymorphic operation stay as they are, and
        // stand for any type: the clause runs at each `perform`'s own.
        let signature = self.program.operations.get(&(effect, handler.operation));
        if let Some(CoreType::Function(params, _, returned)) = signature.map(monomorphic) {
            let taken: Vec<_> = handler
                .params
                .iter()
                .map(|param| self.bound(param.id).unwrap_or(&UNKNOWN).clone())
                .collect();
            let resumed = std::iter::once(returned.as_ref().clone())
                .chain(handler.state.and_then(|binder| self.bound(binder.id)).cloned())
                .collect();
            let pure = CoreEffectRow::pure;
            let resume = CoreType::Function(resumed, pure(), Box::new(result.clone()));
            let found = CoreType::Tuple(taken);
            let expected = CoreType::Tuple(params.clone());
            self.expect(Rule::OperationMismatch, &Some(Cow::Owned(found)), &expected, |this| {
                format!("what {} takes", name(this))
            });
            let found = self.bound(handler.resume.id).map(Cow::Borrowed);
            self.expect(Rule::OperationMismatch, &found, &resume, |this| {
                format!("`resume` in {}", name(this))
            });
        }
        let body = self.expr(&handler.body);
        self.expect(Rule::OperationMismatch, &body, result, |this| {
            format!("the result of {}", name(this))
        });
    }
}

/// `ty` without its quantifier, if it has one.
fn monomorphic(ty: &CoreType) -> &CoreType {
    match ty {
        CoreType::Forall(_, body) => body,
        ty => ty,
    }
}

/// The name `expr` uses, for an error's text.
fn name_of(expr: &CoreExpr) -> Option<Identifier> {
    match expr {
        CoreExpr::Var { var, .. } => Some(var.name),
        CoreExpr::MemberAccess { member, .. } => Some(*member),
        CoreExpr::TyApp { expr, .. } | CoreExpr::Typed { expr, .. } => name_of(expr),
        _ => None,
    }
}
