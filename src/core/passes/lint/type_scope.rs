//! Where a type variable may be named.
//!
//! Inference can leave a type unsolved, so the value rules let a variable
//! nothing binds stand for any type. A pass that takes a `TyLam` apart and
//! forgets to substitute one of its variables leaves the same thing behind,
//! which they would accept. So a variable a `TyLam` bound before the pass must
//! still be under one that binds it.

use std::collections::{BTreeSet, HashMap};

use crate::{
    core::{CoreBinder, CoreExpr, CorePat, CoreType, TypeTable},
    types::{TypeVarId, kind::Kind},
};

/// Type variables that `TyLam`s bind, with their kinds.
pub type Quantified = HashMap<TypeVarId, Kind>;

/// The type variables the `TyLam`s in `expr` bind.
pub fn quantified(expr: &CoreExpr) -> Quantified {
    fn collect(expr: &CoreExpr, found: &mut Quantified) {
        if let CoreExpr::TyLam { vars, .. } = expr {
            found.extend(vars.iter().cloned());
        }
        expr.children().into_iter().for_each(|child| collect(child, found));
    }
    let mut found = Quantified::new();
    collect(expr, &mut found);
    found
}

/// The [`quantified`] variables of `expr` that it names only in scope, which
/// a pass must keep so.
// @KI-341: the rest are inference's doing. It can quantify a function over a
// variable in the type of another function it calls, outside the `TyLam`.
pub fn kept_in_scope(expr: &CoreExpr, types: &TypeTable) -> Quantified {
    let mut found = quantified(expr);
    for var in escaped(expr, &found, types) {
        found.remove(&var);
    }
    found
}

/// The variables of `quantified` that `expr` names outside any `TyLam` that
/// binds them.
pub fn escaped(expr: &CoreExpr, quantified: &Quantified, types: &TypeTable) -> BTreeSet<TypeVarId> {
    let mut scope = Scope { quantified, types, bound: Vec::new(), escaped: BTreeSet::new() };
    if !quantified.is_empty() {
        scope.expr(expr);
    }
    scope.escaped
}

struct Scope<'a> {
    quantified: &'a Quantified,
    types: &'a TypeTable,
    bound: Vec<TypeVarId>,
    escaped: BTreeSet<TypeVarId>,
}

impl Scope<'_> {
    fn ty(&mut self, ty: &CoreType) {
        let named = ty.free_type_vars().into_iter();
        self.escaped.extend(
            named.filter(|var| self.quantified.contains_key(var) && !self.bound.contains(var)),
        );
    }

    fn binder(&mut self, binder: &CoreBinder) {
        if let Some(ty) = binder.ty {
            self.ty(self.types.get(ty));
        }
    }

    fn pattern(&mut self, pat: &CorePat) {
        match pat {
            CorePat::Var(var) => self.binder(var),
            CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
                fields.iter().for_each(|field| self.pattern(field));
            }
            CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
        }
    }

    fn expr(&mut self, expr: &CoreExpr) {
        let outer = self.bound.len();
        match expr {
            CoreExpr::TyLam { vars, .. } => self.bound.extend(vars.iter().map(|(var, _)| *var)),
            CoreExpr::TyApp { tys, .. } => tys.iter().for_each(|ty| self.ty(ty)),
            CoreExpr::Typed { ty, .. } => self.ty(self.types.get(*ty)),
            CoreExpr::Lam { params, param_types, result_ty, .. } => {
                params.iter().for_each(|param| self.binder(param));
                param_types.iter().chain([result_ty]).flatten().for_each(|ty| self.ty(ty));
            }
            CoreExpr::Let { var, .. } | CoreExpr::LetRec { var, .. } => self.binder(var),
            CoreExpr::LetRecGroup { bindings, .. } => {
                bindings.iter().for_each(|(var, _)| self.binder(var));
            }
            CoreExpr::Case { alts, join_ty, .. } => {
                alts.iter().for_each(|alt| self.pattern(&alt.pat));
                join_ty.iter().for_each(|ty| self.ty(ty));
            }
            CoreExpr::Handle { handlers, .. } => {
                for handler in handlers {
                    let binders = handler.params.iter().chain(&handler.state);
                    binders.chain([&handler.resume]).for_each(|binder| self.binder(binder));
                    let types = handler.param_types.iter();
                    types
                        .chain([&handler.state_ty, &handler.resume_ty])
                        .flatten()
                        .for_each(|ty| self.ty(ty));
                }
            }
            CoreExpr::Var { .. }
            | CoreExpr::Lit(..)
            | CoreExpr::App { .. }
            | CoreExpr::Con { .. }
            | CoreExpr::PrimOp { .. }
            | CoreExpr::MemberAccess { .. }
            | CoreExpr::TupleField { .. }
            | CoreExpr::Return { .. }
            | CoreExpr::Perform { .. } => {}
        }
        expr.children().into_iter().for_each(|child| self.expr(child));
        self.bound.truncate(outer);
    }
}
