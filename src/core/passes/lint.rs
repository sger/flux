//! Core IR verification.
//!
//! Validates invariants that must hold after every Core pass:
//! - Binder scope: every variable reference resolves to an in-scope binder
//! - No duplicate binders within a single binding form
//! - Lambda/handler parameter count matches type annotation count
//! - Case expressions have at least one alternative
//! - LetRecGroup has at least one binding
//! - A binder whose type Core records has the rep `rep_of` gives that type
//!   (proposal 0213, rule 8), while `LintFlags::check_reps` is on. The type
//!   is the binder's own, or else the one its binding form records
//! - Every binder has a type of its own, definitions' binders included, while
//!   `LintFlags::require_types` is on
//!
//! Modeled after GHC's Core Lint (`GHC.Core.Lint`) and Flux's Aether
//! verifier (`src/aether/verify.rs`).

pub mod type_scope;
pub mod types;
#[cfg(test)]
pub(super) mod types_tests;

use std::collections::HashSet;

use crate::core::{
    CoreBinder, CoreBinderId, CoreDef, CoreExpr, CoreHandler, CorePat, CoreProgram, CoreType,
    TypeTable, rep_of,
};

/// Fatal Core lint error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreLintError {
    pub kind: CoreLintErrorKind,
    pub message: String,
    /// Name symbol of the top-level definition containing the violation.
    pub def_name: Option<crate::syntax::Identifier>,
}

/// Categories of Core lint violations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreLintErrorKind {
    /// Variable reference with `binder: Some(id)` where `id` is not in scope.
    UnresolvedVar,
    /// Same `CoreBinderId` introduced twice in one binding form.
    DuplicateBinder,
    /// `Lam.param_types` is non-empty but has different length than `params`.
    LamParamTypeMismatch,
    /// `CoreHandler.param_types` is non-empty but has different length than `params`.
    HandlerParamTypeMismatch,
    /// `Case` expression with zero alternatives.
    EmptyCaseAlts,
    /// `LetRecGroup` with zero bindings.
    LetRecGroupEmpty,
    /// A binder's `rep` differs from `rep_of` of the type Core records for it.
    RepMismatch,
    /// A binder has no type of its own.
    UntypedBinder,
    /// Rule 1: a name or an expression doesn't have the type Core records for
    /// its use.
    RecordedTypeMismatch,
    /// Rule 2: a call's arguments don't match its function's parameters.
    CallMismatch,
    /// A type names a variable that the `TyLam` which bound it is no longer
    /// around.
    EscapedTypeVar,
    /// Rule 3: a type argument has the wrong kind, or there are too many.
    TypeArgMismatch,
    /// Rule 4: a binder's type isn't that of what it is bound to, or a
    /// function's result type that of its body.
    BindingMismatch,
    /// Rule 5: a pattern's variable, a guard or an alternative has the wrong
    /// type.
    AlternativeMismatch,
    /// Rule 6: a primitive's operands don't match its signature.
    PrimOpMismatch,
    /// Rule 6: a constructor's fields don't match its declaration.
    ConstructorMismatch,
    /// Rule 7: an operation's arguments, or a handler's clauses, don't match
    /// its declaration.
    OperationMismatch,
    /// Rules 9 to 12: a function performs an effect that its type, or the
    /// place it is used, doesn't allow.
    EffectMismatch,
}

/// Which checks a lint runs, as GHC's `LintFlags` switch checks by pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LintFlags {
    /// Whether each typed binder's `rep` must be `rep_of` its type. Explicit
    /// boxing changes reps by position on purpose (proposal 0210), so it is
    /// off for that pass's output, like GHC's `lf_check_fixed_rep`.
    pub check_reps: bool,
    /// Whether every binder must have a type of its own. Off once the types
    /// are erased: Aether's own binders have only a `rep`.
    pub require_types: bool,
    /// Whether the value rules in [`types`] run. They read types that
    /// [`erase_types`](crate::core::erase_types) removes.
    pub check_types: bool,
}

impl LintFlags {
    /// For explicit boxing's output, where reps no longer follow types.
    pub const AFTER_BOXING: Self =
        Self { check_reps: false, require_types: false, check_types: false };
    /// For Core that still has its types, in a dump or a count.
    pub const LOWERED: Self = Self { check_reps: true, require_types: true, check_types: false };
    /// For Core that still has its types, in a compile whose result runs. A dump merges a
    /// program's modules into one, where functions of the same name collide
    /// and types disagree for no fault of lowering's.
    pub const COMPILED: Self = Self { check_types: true, ..Self::LOWERED };
}

impl Default for LintFlags {
    fn default() -> Self {
        Self { check_reps: true, require_types: false, check_types: false }
    }
}

/// Verify Core IR invariants for an entire program.
///
/// Returns `Ok(())` if all definitions pass, or `Err(errors)` with every
/// violation found (does not stop at the first error).
///
/// All top-level definition binders are in scope for every definition
/// (mutual recursion at the module level).
pub fn lint_core_program(
    program: &CoreProgram,
    flags: LintFlags,
) -> Result<(), Vec<CoreLintError>> {
    let top_level: HashSet<CoreBinderId> = program.defs.iter().map(|d| d.binder.id).collect();
    let mut errors = Vec::new();
    for def in &program.defs {
        let mut linter = Linter::new(top_level.clone(), &program.types, flags);
        linter.require_type(&def.binder);
        linter.expr(&def.expr);
        errors.extend(
            linter.errors.into_iter().map(|e| CoreLintError { def_name: Some(def.name), ..e }),
        );
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// Verify one definition's body as `lint_core_program` does: every top-level
/// binder in `top_level` is in scope. The body is passed on its own because
/// `--verify-each` checks it between passes, while it is out of its
/// definition (0190 §14), so its program's types come with it.
pub fn lint_core_expr(
    expr: &CoreExpr,
    top_level: &HashSet<CoreBinderId>,
    types: &TypeTable,
    flags: LintFlags,
) -> Result<(), Vec<CoreLintError>> {
    let mut linter = Linter::new(top_level.clone(), types, flags);
    linter.expr(expr);
    linter.finish()
}

/// The binders in `def`'s body with no type Core records: the binder has
/// none, and its binding form gives none, so rule 8 has nothing to check them against.
/// `--metrics` reports the sum as `core_untyped_binders`, which should be 0.
pub fn untyped_binders(def: &CoreDef, types: &TypeTable) -> usize {
    // Only the count is wanted: the walk starts with nothing in scope, and
    // what it reports is dropped.
    let mut linter = Linter::new(HashSet::new(), types, LintFlags::AFTER_BOXING);
    linter.expr(&def.expr);
    linter.untyped
}

/// One definition's walk: the binders in scope, the types its definition
/// records for its binders, its program's types, and what has been found so
/// far.
struct Linter<'a> {
    in_scope: HashSet<CoreBinderId>,
    types: &'a TypeTable,
    flags: LintFlags,
    errors: Vec<CoreLintError>,
    /// Binders bound so far with no type to check, for [`untyped_binders`].
    untyped: usize,
}

impl<'a> Linter<'a> {
    fn new(in_scope: HashSet<CoreBinderId>, types: &'a TypeTable, flags: LintFlags) -> Self {
        Self { in_scope, types, flags, errors: Vec::new(), untyped: 0 }
    }

    fn finish(self) -> Result<(), Vec<CoreLintError>> {
        if self.errors.is_empty() { Ok(()) } else { Err(self.errors) }
    }

    fn report(&mut self, kind: CoreLintErrorKind, message: String) {
        self.errors.push(CoreLintError { kind, message, def_name: None });
    }

    /// Runs `f` with the current scope, then puts the scope back.
    fn scoped(&mut self, f: impl FnOnce(&mut Self)) {
        let saved = self.in_scope.clone();
        f(self);
        self.in_scope = saved;
    }

    /// Brings `binder` into scope. Its type is its own, if it has one, or
    /// else `ty`, the type its binding form records. Rule 8 has nothing to
    /// check a binder with neither against.
    fn bind(&mut self, binder: &CoreBinder, ty: Option<&CoreType>) {
        self.in_scope.insert(binder.id);
        self.require_type(binder);
        let types = self.types;
        let Some(ty) = binder.ty.map(|id| types.get(id)).or(ty) else {
            self.untyped += 1;
            return;
        };
        let expected = rep_of(ty);
        if self.flags.check_reps && binder.rep != expected {
            self.report(
                CoreLintErrorKind::RepMismatch,
                format!(
                    "binder {:?} (`{}`) has rep {:?}, but its type {ty:?} has rep {expected:?}",
                    binder.id,
                    binder.name.as_u32(),
                    binder.rep
                ),
            );
        }
    }

    /// Reports `binder` when it has no type and the flags require one. A type
    /// its binding form records beside it does not count.
    fn require_type(&mut self, binder: &CoreBinder) {
        if self.flags.require_types && binder.ty.is_none() {
            self.report(
                CoreLintErrorKind::UntypedBinder,
                format!("binder {:?} (`{}`) has no type", binder.id, binder.name.as_u32()),
            );
        }
    }

    fn expr(&mut self, expr: &CoreExpr) {
        match expr {
            CoreExpr::Var { var, .. } => {
                if let Some(id) = var.binder
                    && !self.in_scope.contains(&id)
                {
                    self.report(
                        CoreLintErrorKind::UnresolvedVar,
                        format!(
                            "variable `{}` references binder {:?} which is not in scope",
                            var.name.as_u32(),
                            id
                        ),
                    );
                }
            }

            CoreExpr::Lit(..) => {}

            CoreExpr::Lam { params, param_types, body, .. } => {
                if !param_types.is_empty() && param_types.len() != params.len() {
                    self.report(
                        CoreLintErrorKind::LamParamTypeMismatch,
                        format!(
                            "Lam has {} params but {} param_types",
                            params.len(),
                            param_types.len()
                        ),
                    );
                }
                self.check_duplicate_binders(params.iter().map(|b| b.id), "Lam");
                self.scoped(|this| {
                    for (i, p) in params.iter().enumerate() {
                        this.bind(p, param_types.get(i).and_then(Option::as_ref));
                    }
                    this.expr(body);
                });
            }

            CoreExpr::App { func, args, .. } => {
                self.expr(func);
                for arg in args {
                    self.expr(arg);
                }
            }

            CoreExpr::Let { var, rhs, body, .. } => {
                self.expr(rhs);
                self.scoped(|this| {
                    this.bind(var, None);
                    this.expr(body);
                });
            }

            CoreExpr::LetRec { var, rhs, body, .. } => {
                self.scoped(|this| {
                    this.bind(var, None);
                    this.expr(rhs);
                    this.expr(body);
                });
            }

            CoreExpr::LetRecGroup { bindings, body, .. } => {
                if bindings.is_empty() {
                    self.report(
                        CoreLintErrorKind::LetRecGroupEmpty,
                        "LetRecGroup has zero bindings".to_string(),
                    );
                }
                self.check_duplicate_binders(bindings.iter().map(|(b, _)| b.id), "LetRecGroup");
                self.scoped(|this| {
                    for (binder, _) in bindings {
                        this.bind(binder, None);
                    }
                    for (_, rhs) in bindings {
                        this.expr(rhs);
                    }
                    this.expr(body);
                });
            }

            CoreExpr::Case { scrutinee, alts, .. } => {
                self.expr(scrutinee);
                for alt in alts {
                    self.scoped(|this| {
                        this.bind_pat(&alt.pat);
                        if let Some(guard) = &alt.guard {
                            this.expr(guard);
                        }
                        this.expr(&alt.rhs);
                    });
                }
            }

            CoreExpr::Con { fields, .. } => {
                for field in fields {
                    self.expr(field);
                }
            }

            CoreExpr::PrimOp { args, .. } | CoreExpr::Perform { args, .. } => {
                for arg in args {
                    self.expr(arg);
                }
            }

            CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
                self.expr(object);
            }

            CoreExpr::Return { value, .. }
            | CoreExpr::TyLam { expr: value, .. }
            | CoreExpr::TyApp { expr: value, .. }
            | CoreExpr::Typed { expr: value, .. } => {
                self.expr(value);
            }

            CoreExpr::Handle { body, parameter, handlers, .. } => {
                if let Some(parameter) = parameter {
                    self.expr(parameter);
                }
                self.expr(body);
                for handler in handlers {
                    self.handler(handler);
                }
            }
        }
    }

    /// Lint one effect handler arm.
    fn handler(&mut self, handler: &CoreHandler) {
        if !handler.param_types.is_empty() && handler.param_types.len() != handler.params.len() {
            self.report(
                CoreLintErrorKind::HandlerParamTypeMismatch,
                format!(
                    "Handler has {} params but {} param_types",
                    handler.params.len(),
                    handler.param_types.len()
                ),
            );
        }
        self.scoped(|this| {
            for (i, p) in handler.params.iter().enumerate() {
                this.bind(p, handler.param_types.get(i).and_then(Option::as_ref));
            }
            if let Some(state) = &handler.state {
                this.bind(state, handler.state_ty.as_ref());
            }
            this.bind(&handler.resume, None);
            this.expr(&handler.body);
        });
    }

    /// Brings the binders a pattern introduces into scope.
    fn bind_pat(&mut self, pat: &CorePat) {
        match pat {
            CorePat::Var(binder) => self.bind(binder, None),
            CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
                for f in fields {
                    self.bind_pat(f);
                }
            }
            CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
        }
    }

    /// Check for duplicate binder IDs in a single binding form.
    fn check_duplicate_binders(&mut self, ids: impl Iterator<Item = CoreBinderId>, context: &str) {
        let mut seen = HashSet::new();
        for id in ids {
            if !seen.insert(id) {
                self.report(
                    CoreLintErrorKind::DuplicateBinder,
                    format!("duplicate binder {id:?} in {context}"),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::*;
    use crate::diagnostics::position::Span;
    use crate::syntax::symbol::Symbol;

    fn s() -> Span {
        Span::default()
    }

    fn binder(id: u32) -> CoreBinder {
        CoreBinder::new(CoreBinderId(id), Symbol::new(id))
    }

    fn var_ref(id: u32) -> CoreVarRef {
        CoreVarRef { name: Symbol::new(id), binder: Some(CoreBinderId(id)) }
    }

    fn external_var_ref(name: u32) -> CoreVarRef {
        CoreVarRef { name: Symbol::new(name), binder: None }
    }

    fn make_program(defs: Vec<CoreDef>) -> CoreProgram {
        CoreProgram::new(defs, Vec::new())
    }

    fn make_def(id: u32, expr: CoreExpr) -> CoreDef {
        CoreDef {
            name: Symbol::new(id),
            binder: binder(id),
            expr,
            is_dict_def: false,
            borrow_signature: None,
            result_ty: None,
            is_anonymous: false,
            is_recursive: false,
            fip: None,
            span: s(),
        }
    }

    // ── Passing cases ────────────────────────────────────────────────────

    #[test]
    fn lint_passes_for_simple_literal() {
        let program = make_program(vec![make_def(0, CoreExpr::Lit(CoreLit::Int(42), s()))]);
        assert!(lint_core_program(&program, LintFlags::default()).is_ok());
    }

    #[test]
    fn lint_passes_for_lambda_with_bound_var() {
        let program = make_program(vec![make_def(
            0,
            CoreExpr::Lam {
                params: vec![binder(1)],
                param_types: vec![],
                result_ty: None,
                body: Box::new(CoreExpr::Var { var: var_ref(1), span: s() }),
                span: s(),
            },
        )]);
        assert!(lint_core_program(&program, LintFlags::default()).is_ok());
    }

    #[test]
    fn lint_passes_for_external_var() {
        let program =
            make_program(vec![make_def(0, CoreExpr::Var { var: external_var_ref(99), span: s() })]);
        assert!(lint_core_program(&program, LintFlags::default()).is_ok());
    }

    #[test]
    fn lint_passes_for_let_binding() {
        let program = make_program(vec![make_def(
            0,
            CoreExpr::Let {
                var: binder(1),
                rhs: Box::new(CoreExpr::Lit(CoreLit::Int(1), s())),
                body: Box::new(CoreExpr::Var { var: var_ref(1), span: s() }),
                span: s(),
            },
        )]);
        assert!(lint_core_program(&program, LintFlags::default()).is_ok());
    }

    #[test]
    fn lint_passes_for_self_recursive_letrec() {
        // LetRec: var is in scope within its own RHS
        let program = make_program(vec![make_def(
            0,
            CoreExpr::LetRec {
                var: binder(1),
                rhs: Box::new(CoreExpr::Var { var: var_ref(1), span: s() }),
                body: Box::new(CoreExpr::Var { var: var_ref(1), span: s() }),
                span: s(),
            },
        )]);
        assert!(lint_core_program(&program, LintFlags::default()).is_ok());
    }

    // ── Failing cases ────────────────────────────────────────────────────

    #[test]
    fn lint_catches_unresolved_var() {
        let program = make_program(vec![make_def(
            0,
            CoreExpr::Var {
                var: var_ref(99), // not in scope
                span: s(),
            },
        )]);
        let errors = lint_core_program(&program, LintFlags::default()).unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].kind, CoreLintErrorKind::UnresolvedVar);
    }

    #[test]
    fn lint_catches_duplicate_binders_in_lam() {
        let program = make_program(vec![make_def(
            0,
            CoreExpr::Lam {
                params: vec![binder(1), binder(1)], // duplicate
                param_types: vec![],
                result_ty: None,
                body: Box::new(CoreExpr::Lit(CoreLit::Unit, s())),
                span: s(),
            },
        )]);
        let errors = lint_core_program(&program, LintFlags::default()).unwrap_err();
        assert!(errors.iter().any(|e| e.kind == CoreLintErrorKind::DuplicateBinder));
    }

    #[test]
    fn lint_catches_param_type_mismatch() {
        let program = make_program(vec![make_def(
            0,
            CoreExpr::Lam {
                params: vec![binder(1), binder(2)],
                param_types: vec![Some(CoreType::Int)], // 1 type for 2 params
                result_ty: None,
                body: Box::new(CoreExpr::Lit(CoreLit::Unit, s())),
                span: s(),
            },
        )]);
        let errors = lint_core_program(&program, LintFlags::default()).unwrap_err();
        assert!(errors.iter().any(|e| e.kind == CoreLintErrorKind::LamParamTypeMismatch));
    }

    #[test]
    fn lint_catches_empty_letrec_group() {
        let program = make_program(vec![make_def(
            0,
            CoreExpr::LetRecGroup {
                bindings: vec![], // empty
                body: Box::new(CoreExpr::Lit(CoreLit::Unit, s())),
                span: s(),
            },
        )]);
        let errors = lint_core_program(&program, LintFlags::default()).unwrap_err();
        assert!(errors.iter().any(|e| e.kind == CoreLintErrorKind::LetRecGroupEmpty));
    }

    #[test]
    fn lint_catches_var_out_of_scope_after_let() {
        // let x = 1 in (let y = 2 in y) followed by referencing y outside
        // Simulate: Let x = 1 in App(Lam([y], y), [Var(y_outside_scope)])
        let program = make_program(vec![make_def(
            0,
            CoreExpr::Let {
                var: binder(1),
                rhs: Box::new(CoreExpr::Lit(CoreLit::Int(1), s())),
                body: Box::new(CoreExpr::Var {
                    var: var_ref(2), // binder 2 is NOT in scope
                    span: s(),
                }),
                span: s(),
            },
        )]);
        let errors = lint_core_program(&program, LintFlags::default()).unwrap_err();
        assert_eq!(errors[0].kind, CoreLintErrorKind::UnresolvedVar);
    }

    // ── Rule 8: a typed binder's rep is `rep_of` its type ────────────────

    fn int_lam(param: CoreBinder) -> CoreExpr {
        CoreExpr::Lam {
            params: vec![param],
            param_types: vec![Some(CoreType::Int)],
            result_ty: None,
            body: Box::new(CoreExpr::Var { var: var_ref(1), span: s() }),
            span: s(),
        }
    }

    /// A program of `let x = 1 in x`, where `x` is an `Int` with rep `rep`.
    fn typed_let_program(rep: FluxRep) -> CoreProgram {
        let mut program = make_program(Vec::new());
        let ty = Some(program.types.intern(CoreType::Int));
        program.defs.push(make_def(
            0,
            CoreExpr::Let {
                var: CoreBinder { rep, ty, ..binder(1) },
                rhs: Box::new(CoreExpr::Lit(CoreLit::Int(1), s())),
                body: Box::new(CoreExpr::Var { var: var_ref(1), span: s() }),
                span: s(),
            },
        ));
        program
    }

    fn rep_mismatches(result: Result<(), Vec<CoreLintError>>) -> usize {
        result
            .err()
            .unwrap_or_default()
            .iter()
            .filter(|e| e.kind == CoreLintErrorKind::RepMismatch)
            .count()
    }

    #[test]
    fn a_lambda_parameter_typed_int_must_be_int_rep() {
        let tagged = make_program(vec![make_def(0, int_lam(binder(1)))]);
        assert_eq!(rep_mismatches(lint_core_program(&tagged, LintFlags::default())), 1);

        let raw = CoreBinder::with_rep(CoreBinderId(1), Symbol::new(1), FluxRep::IntRep);
        let matching = make_program(vec![make_def(0, int_lam(raw))]);
        assert!(lint_core_program(&matching, LintFlags::default()).is_ok());
    }

    #[test]
    fn a_typed_let_binder_must_match_its_rep() {
        let matching = typed_let_program(FluxRep::IntRep);
        assert!(lint_core_program(&matching, LintFlags::default()).is_ok());

        let program = typed_let_program(FluxRep::TaggedRep);
        assert_eq!(rep_mismatches(lint_core_program(&program, LintFlags::default())), 1);

        // `--verify-each` lints a body between passes, out of its definition.
        let def = &program.defs[0];
        let top_level = HashSet::from([def.binder.id]);
        let per_pass = lint_core_expr(&def.expr, &top_level, &program.types, LintFlags::default());
        assert_eq!(rep_mismatches(per_pass), 1);
    }

    /// A binder's own type comes first: a typed binder made with the wrong
    /// rep is caught wherever it is bound, here as a pattern variable, which
    /// no binding form types.
    #[test]
    fn a_binder_s_own_type_is_checked_against_its_rep() {
        let case = |pat_binder| CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Lit(CoreLit::Int(1), s())),
            alts: vec![CoreAlt {
                pat: CorePat::Var(pat_binder),
                guard: None,
                rhs: CoreExpr::Var { var: var_ref(1), span: s() },
                span: s(),
            }],
            join_ty: None,
            span: s(),
        };
        let mut program = make_program(Vec::new());
        let int = program.types.intern(CoreType::Int);
        let typed = CoreBinder::typed(CoreBinderId(1), Symbol::new(1), int, &program.types);
        assert_eq!(typed.rep, FluxRep::IntRep);
        program.defs.push(make_def(0, case(typed)));
        assert!(lint_core_program(&program, LintFlags::default()).is_ok());
        assert_eq!(untyped_binders(&program.defs[0], &program.types), 0);

        program.defs[0] = make_def(0, case(CoreBinder { rep: FluxRep::TaggedRep, ..typed }));
        assert_eq!(rep_mismatches(lint_core_program(&program, LintFlags::default())), 1);
    }

    /// `\(x: Int) -> let y = 1 in y`: the lambda types `x`, nothing types `y`
    /// until it has a type of its own.
    #[test]
    fn untyped_binders_counts_the_binders_rule_8_has_no_type_for() {
        let def = |y: CoreBinder| {
            let body = CoreExpr::Let {
                var: y,
                rhs: Box::new(CoreExpr::Lit(CoreLit::Int(1), s())),
                body: Box::new(CoreExpr::Var { var: var_ref(2), span: s() }),
                span: s(),
            };
            let lam = CoreExpr::Lam {
                params: vec![binder(1)],
                param_types: vec![Some(CoreType::Int)],
                result_ty: None,
                body: Box::new(body),
                span: s(),
            };
            make_def(0, lam)
        };
        let mut types = TypeTable::default();
        assert_eq!(untyped_binders(&def(binder(2)), &types), 1);
        let int = types.intern(CoreType::Int);
        let typed = CoreBinder::typed(CoreBinderId(2), Symbol::new(2), int, &types);
        assert_eq!(untyped_binders(&def(typed), &types), 0);
    }

    /// `\(x: Int) -> x` whose lambda types `x`: lowering must type the
    /// binders themselves, the parameter's and the definition's.
    #[test]
    fn lowering_s_output_must_type_every_binder() {
        let untyped = make_program(vec![make_def(
            0,
            int_lam(CoreBinder { rep: FluxRep::IntRep, ..binder(1) }),
        )]);
        assert!(lint_core_program(&untyped, LintFlags::default()).is_ok());
        let errors = lint_core_program(&untyped, LintFlags::LOWERED).unwrap_err();
        let kinds: Vec<_> = errors.iter().map(|e| &e.kind).collect();
        assert_eq!(kinds, [&CoreLintErrorKind::UntypedBinder, &CoreLintErrorKind::UntypedBinder]);

        let mut typed = make_program(Vec::new());
        let int = typed.types.intern(CoreType::Int);
        let param = CoreBinder::typed(CoreBinderId(1), Symbol::new(1), int, &typed.types);
        let mut def = make_def(0, int_lam(param));
        let function = CoreType::Function(
            vec![CoreType::Int],
            CoreEffectRow::new([], None),
            Box::new(CoreType::Int),
        );
        let function = typed.types.intern(function);
        def.binder = CoreBinder::typed(CoreBinderId(0), Symbol::new(0), function, &typed.types);
        typed.defs.push(def);
        assert!(lint_core_program(&typed, LintFlags::LOWERED).is_ok());
    }

    #[test]
    fn reps_are_not_checked_after_explicit_boxing() {
        let mut program = typed_let_program(FluxRep::TaggedRep);
        program.defs.push(make_def(2, int_lam(binder(1))));
        assert!(lint_core_program(&program, LintFlags::AFTER_BOXING).is_ok());
    }

    #[test]
    fn lint_passes_for_case_with_pattern_binders() {
        let program = make_program(vec![make_def(
            0,
            CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Lit(CoreLit::Int(1), s())),
                alts: vec![CoreAlt {
                    pat: CorePat::Var(binder(1)),
                    guard: None,
                    rhs: CoreExpr::Var { var: var_ref(1), span: s() },
                    span: s(),
                }],
                join_ty: None,
                span: s(),
            },
        )]);
        assert!(lint_core_program(&program, LintFlags::default()).is_ok());
    }
}
