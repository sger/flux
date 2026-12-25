/// A-Normal Form (ANF) normalization pass.
///
/// Flattens nested subexpressions so every non-trivial intermediate value
/// is bound to a `Let`. After ANF, compound expressions (App, PrimOp, Con)
/// only contain *trivial* operands (Var or Lit).
///
/// ```text
/// Before:  PrimOp(Add, [App(f, [x]), Lit(1)])
/// After:   Let(t1, App(f, [x]),
///            Let(t2, PrimOp(Add, [Var(t1), Lit(1)]),
///              Var(t2)))
/// ```
///
/// Trivial expressions that are NOT let-bound:
/// - `Var`
/// - `Lit`
///
/// This simplifies the Core→CFG lowering (`to_ir.rs`) because each `Let`
/// maps directly to one IR instruction.
use super::type_layers::is_unchecked;
use crate::{
    core::{
        CoreBinder, CoreBinderId, CoreDef, CoreExpr, CorePrimOp, FluxRep,
        type_of::{TypeOf, clause_binders, pattern_binders},
    },
    diagnostics::position::Span,
};

/// ANF-normalize a `CoreExpr`.
///
/// The `next_id` counter is used to allocate fresh `CoreBinderId`s for
/// synthetic let-bindings. It should start above the maximum binder ID
/// in the program. `types` gives each of them its type.
pub fn anf_normalize(expr: CoreExpr, next_id: &mut u32, types: &mut TypeOf<'_>) -> CoreExpr {
    Anf { next_id, types }.expr(expr)
}

/// How many arguments a full call of the function `def` takes, and the
/// representation its HM result type has.
pub fn def_result_rep(def: &CoreDef) -> Option<(usize, FluxRep)> {
    let (arity, ret) = match &def.expr {
        CoreExpr::Lam { params, result_ty: Some(ret), .. } => (params.len(), ret),
        CoreExpr::Lam { params, .. } => (params.len(), def.result_ty.as_ref()?.peel_function()?.1),
        _ => return None,
    };
    Some((arity, crate::core::rep_of(ret)))
}

/// Is this expression trivial (no need to let-bind)?
fn is_trivial(expr: &CoreExpr) -> bool {
    matches!(expr.untyped(), CoreExpr::Var { .. } | CoreExpr::Lit(_, _))
}

/// `Module.member`, where `Module` names an imported module, not a value.
fn is_module_member(expr: &CoreExpr) -> bool {
    matches!(
        expr.untyped(),
        CoreExpr::MemberAccess { object, .. }
            if matches!(object.untyped(), CoreExpr::Var { var, .. } if var.binder.is_none())
    )
}

/// Determine the result representation of a primop.
pub fn primop_result_rep(op: &CorePrimOp) -> FluxRep {
    match op {
        // Typed integer arithmetic → IntRep
        CorePrimOp::IAdd
        | CorePrimOp::ISub
        | CorePrimOp::IMul
        | CorePrimOp::IDiv
        | CorePrimOp::IMod
        | CorePrimOp::BitAnd
        | CorePrimOp::BitOr
        | CorePrimOp::BitXor
        | CorePrimOp::BitShl
        | CorePrimOp::BitShr
        | CorePrimOp::UnboxInt
        | CorePrimOp::UnboxIntMove => FluxRep::IntRep,
        CorePrimOp::BoxInt => FluxRep::TaggedRep,
        CorePrimOp::BoxFloat => FluxRep::BoxedRep,

        // Typed float arithmetic → FloatRep
        CorePrimOp::FAdd
        | CorePrimOp::FSub
        | CorePrimOp::FMul
        | CorePrimOp::FDiv
        | CorePrimOp::FSqrt
        | CorePrimOp::FSin
        | CorePrimOp::FCos
        | CorePrimOp::FExp
        | CorePrimOp::FLog
        | CorePrimOp::FFloor
        | CorePrimOp::FCeil
        | CorePrimOp::FRound
        | CorePrimOp::FTan
        | CorePrimOp::FAsin
        | CorePrimOp::FAcos
        | CorePrimOp::FAtan
        | CorePrimOp::FSinh
        | CorePrimOp::FCosh
        | CorePrimOp::FTanh
        | CorePrimOp::FTruncate
        | CorePrimOp::FNeg
        | CorePrimOp::UnboxFloat
        | CorePrimOp::UnboxFloatMove => FluxRep::FloatRep,

        // Comparisons → BoolRep
        CorePrimOp::Eq
        | CorePrimOp::NEq
        | CorePrimOp::Lt
        | CorePrimOp::Le
        | CorePrimOp::Gt
        | CorePrimOp::Ge
        | CorePrimOp::ICmpEq
        | CorePrimOp::ICmpNe
        | CorePrimOp::ICmpLt
        | CorePrimOp::ICmpLe
        | CorePrimOp::ICmpGt
        | CorePrimOp::ICmpGe
        | CorePrimOp::FCmpEq
        | CorePrimOp::FCmpNe
        | CorePrimOp::FCmpLt
        | CorePrimOp::FCmpLe
        | CorePrimOp::FCmpGt
        | CorePrimOp::FCmpGe
        | CorePrimOp::And
        | CorePrimOp::Or
        | CorePrimOp::Not => FluxRep::BoolRep,

        // String operations → BoxedRep
        CorePrimOp::Concat
        | CorePrimOp::Interpolate
        | CorePrimOp::StringConcat
        | CorePrimOp::StringSlice
        | CorePrimOp::ToString
        | CorePrimOp::Split
        | CorePrimOp::Trim
        | CorePrimOp::Upper
        | CorePrimOp::Lower
        | CorePrimOp::Replace
        | CorePrimOp::Substring => FluxRep::BoxedRep,

        // Collection constructors → BoxedRep
        CorePrimOp::MakeList
        | CorePrimOp::MakeArray
        | CorePrimOp::MakeTuple
        | CorePrimOp::MakeHash => FluxRep::BoxedRep,

        // Array/HAMT operations that return collections → BoxedRep
        CorePrimOp::ArrayConcat
        | CorePrimOp::ArraySlice
        | CorePrimOp::ArrayPush
        | CorePrimOp::HamtSet
        | CorePrimOp::HamtDelete
        | CorePrimOp::HamtKeys
        | CorePrimOp::HamtValues => FluxRep::BoxedRep,

        // Length operations → IntRep
        CorePrimOp::StringLength | CorePrimOp::ArrayLen => FluxRep::IntRep,

        // I/O → UnitRep (print/println) or BoxedRep (read)
        CorePrimOp::Print
        | CorePrimOp::Println
        | CorePrimOp::DebugTrace
        | CorePrimOp::WriteFile => FluxRep::UnitRep,
        CorePrimOp::ReadFile
        | CorePrimOp::TryReadFile
        | CorePrimOp::FsWriteFile
        | CorePrimOp::FsCreateDirAll
        | CorePrimOp::FsRemoveFile
        | CorePrimOp::FsRemoveDirAll
        | CorePrimOp::FsRename
        | CorePrimOp::FsListDir
        | CorePrimOp::FsMetadata
        | CorePrimOp::Sha256
        | CorePrimOp::Sha256File
        | CorePrimOp::EnvVar
        | CorePrimOp::EnvArgs
        | CorePrimOp::EnvCwd
        | CorePrimOp::EnvHomeDir
        | CorePrimOp::ProcRun
        | CorePrimOp::ReadStdin
        | CorePrimOp::ReadLines => FluxRep::BoxedRep,

        // Polymorphic / unknown → TaggedRep
        _ => FluxRep::TaggedRep,
    }
}

/// The temporaries an expression needs, the first computed first.
type Bindings = Vec<(CoreBinder, CoreExpr)>;

/// Wrap a body expression with accumulated let-bindings (innermost last).
fn wrap_lets(bindings: Bindings, body: CoreExpr, span: Span) -> CoreExpr {
    bindings.into_iter().rev().fold(body, |acc, (binder, rhs)| CoreExpr::Let {
        var: binder,
        rhs: Box::new(rhs),
        body: Box::new(acc),
        span,
    })
}

struct Anf<'a, 'p> {
    next_id: &'a mut u32,
    types: &'a mut TypeOf<'p>,
}

impl Anf<'_, '_> {
    /// Recursively ANF-normalize an expression.
    fn expr(&mut self, expr: CoreExpr) -> CoreExpr {
        let span = expr.span();
        let mut bindings = Vec::new();
        let expr = self.parts(expr, &mut bindings);
        wrap_lets(bindings, expr, span)
    }

    fn boxed(&mut self, expr: CoreExpr) -> Box<CoreExpr> {
        Box::new(self.expr(expr))
    }

    fn boxed_under(
        &mut self,
        binders: impl IntoIterator<Item = CoreBinder>,
        expr: CoreExpr,
    ) -> Box<CoreExpr> {
        Box::new(self.expr_under(binders, expr))
    }

    fn expr_under(
        &mut self,
        binders: impl IntoIterator<Item = CoreBinder>,
        expr: CoreExpr,
    ) -> CoreExpr {
        let next_id = &mut *self.next_id;
        self.types.under(binders, |types| Anf { next_id, types }.expr(expr))
    }

    /// `expr` normalized, and trivial: a temporary in `bindings` if it isn't
    /// already.
    fn atom(&mut self, expr: CoreExpr, bindings: &mut Bindings) -> CoreExpr {
        let expr = self.expr(expr);
        self.named(expr, bindings)
    }

    fn atoms(&mut self, exprs: Vec<CoreExpr>, bindings: &mut Bindings) -> Vec<CoreExpr> {
        exprs.into_iter().map(|expr| self.atom(expr, bindings)).collect()
    }

    /// `expr`, already normalized, as a temporary if it isn't trivial.
    fn named(&mut self, expr: CoreExpr, bindings: &mut Bindings) -> CoreExpr {
        if is_trivial(&expr) {
            return expr;
        }
        let span = expr.span();
        let id = CoreBinderId(*self.next_id);
        *self.next_id += 1;
        // Use the 4_000_000 range for ANF synthetic symbols.
        let sym = crate::syntax::symbol::Symbol::new(4_000_000 + id.0);
        let ty = self.types.type_of(&expr);
        let binder = CoreBinder::typed(id, sym, ty, self.types.types);
        // The temporary has the type the value really has, so its use is what
        // disagrees now.
        let unchecked = is_unchecked(&expr);
        bindings.push((binder, expr));
        let temporary = CoreExpr::bound_var(&binder, span);
        if unchecked { temporary.unchecked() } else { temporary }
    }

    /// `expr` normalized, with the temporaries it needs added to `bindings`
    /// rather than bound around it: the types recorded for `expr` stay on it.
    fn parts(&mut self, expr: CoreExpr, bindings: &mut Bindings) -> CoreExpr {
        match expr {
            CoreExpr::Typed { expr, ty, span } => {
                CoreExpr::Typed { expr: Box::new(self.parts(*expr, bindings)), ty, span }
            }
            CoreExpr::TyApp { expr, tys, span } => {
                CoreExpr::TyApp { expr: Box::new(self.parts(*expr, bindings)), tys, span }
            }
            // Its temporaries can name the type variables it binds.
            CoreExpr::TyLam { vars, expr, span } => {
                CoreExpr::TyLam { vars, expr: self.boxed(*expr), span }
            }

            // Trivial — already in ANF.
            CoreExpr::Var { .. } | CoreExpr::Lit(_, _) => expr,

            // Lambda — normalize body only (params stay as-is).
            CoreExpr::Lam { params, param_types, result_ty, body, span } => {
                let body = self.boxed_under(params.clone(), *body);
                CoreExpr::Lam { params, param_types, result_ty, body, span }
            }

            // Application — normalize func and each arg to atoms.
            CoreExpr::App { func, args, span } => {
                let func = self.expr(*func);
                // A module member stays the callee, so Aether can look up the
                // imported function's signature: hoisted, it is a call to an
                // unknown function, given arguments the function may only borrow.
                let func = if is_module_member(&func) { func } else { self.named(func, bindings) };
                CoreExpr::App { func: Box::new(func), args: self.atoms(args, bindings), span }
            }

            // Let — normalize RHS and body.
            CoreExpr::Let { var, rhs, body, span } => {
                let rhs = self.boxed(*rhs);
                CoreExpr::Let { var, rhs, body: self.boxed_under([var], *body), span }
            }

            // LetRec — normalize RHS and body.
            CoreExpr::LetRec { var, rhs, body, span } => {
                let rhs = self.boxed_under([var], *rhs);
                CoreExpr::LetRec { var, rhs, body: self.boxed_under([var], *body), span }
            }

            // LetRecGroup — normalize all RHS and body.
            CoreExpr::LetRecGroup { bindings: group, body, span } => {
                let vars: Vec<_> = group.iter().map(|(var, _)| *var).collect();
                let group = group
                    .into_iter()
                    .map(|(var, rhs)| (var, self.boxed_under(vars.clone(), *rhs)))
                    .collect();
                let body = self.boxed_under(vars, *body);
                CoreExpr::LetRecGroup { bindings: group, body, span }
            }

            // Case — normalize scrutinee to atom, normalize alt bodies.
            CoreExpr::Case { scrutinee, alts, join_ty, span } => {
                let scrutinee = Box::new(self.atom(*scrutinee, bindings));
                let alts = alts
                    .into_iter()
                    .map(|mut alt| {
                        let bound = pattern_binders(&alt.pat);
                        alt.rhs = self.expr_under(bound.clone(), alt.rhs);
                        alt.guard = alt.guard.map(|guard| self.expr_under(bound, guard));
                        alt
                    })
                    .collect();
                CoreExpr::Case { scrutinee, alts, join_ty, span }
            }

            // Constructor, primop, perform — normalize operands to atoms.
            CoreExpr::Con { tag, fields, span } => {
                CoreExpr::Con { tag, fields: self.atoms(fields, bindings), span }
            }
            CoreExpr::PrimOp { op, args, span } => {
                CoreExpr::PrimOp { op, args: self.atoms(args, bindings), span }
            }
            CoreExpr::Perform { effect, operation, args, span } => {
                CoreExpr::Perform { effect, operation, args: self.atoms(args, bindings), span }
            }

            // Return — normalize value to atom.
            CoreExpr::Return { value, span } => {
                CoreExpr::Return { value: Box::new(self.atom(*value, bindings)), span }
            }

            // Handle — normalize body and handler bodies.
            CoreExpr::Handle { body, effect, parameter, handlers, span } => {
                let body = self.boxed(*body);
                let parameter = parameter.map(|parameter| self.boxed(*parameter));
                let handlers = handlers
                    .into_iter()
                    .map(|mut handler| {
                        handler.body = self.expr_under(clause_binders(&handler), handler.body);
                        handler
                    })
                    .collect();
                CoreExpr::Handle { body, effect, parameter, handlers, span }
            }

            // MemberAccess, TupleField — normalize object to atom.
            CoreExpr::MemberAccess { object, member, span } => CoreExpr::MemberAccess {
                object: Box::new(self.atom(*object, bindings)),
                member,
                span,
            },
            CoreExpr::TupleField { object, index, span } => {
                CoreExpr::TupleField { object: Box::new(self.atom(*object, bindings)), index, span }
            }
        }
    }
}
