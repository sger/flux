//! Gives a polymorphic expression its type arguments.
//!
//! `(Λa. λx: a. x)@[Int]` becomes `λx: Int. x`. Inlining a polymorphic `let`
//! leaves the first, and the simplifier only looks for the second. It runs
//! before `beta_reduce`, apart from it because a new type needs the table.
//!
//! A binder's representation is its type's, so it changes too: `x` was a
//! tagged word and is now a raw Int.

use std::collections::{BTreeSet, HashMap};

use super::type_layers::is_unchecked;
use crate::{
    core::{CoreBinder, CoreExpr, CoreHandler, CorePat, CoreType, TypeId, TypeTable},
    types::{TypeVarId, kind::Kind},
};

type TypeSubst = HashMap<TypeVarId, CoreType>;

/// Applies each `TyLam` in `expr` that is given its type arguments.
pub(super) fn apply_type_lambdas(expr: &mut CoreExpr, types: &mut TypeTable) {
    for child in expr.children_mut() {
        apply_type_lambdas(child, types);
    }
    let CoreExpr::TyApp { expr: polymorphic, tys, .. } = expr else {
        return;
    };
    let unchecked = is_unchecked(polymorphic);
    if let Some((vars, body)) = type_lambda(polymorphic)
        && vars.len() == tys.len()
    {
        let subst = vars.iter().map(|(var, _)| *var).zip(tys.drain(..)).collect();
        let mut body = std::mem::replace(body, CoreExpr::placeholder());
        substitute(&mut body, &subst, types);
        *expr = if unchecked { body.unchecked() } else { body };
    }
}

/// The variables and the body of the `TyLam` that `expr` is. A `Typed` around
/// one records its polymorphic type, which says nothing of an instance's.
fn type_lambda(expr: &mut CoreExpr) -> Option<(&[(TypeVarId, Kind)], &mut CoreExpr)> {
    match expr {
        CoreExpr::Typed { expr, .. } => type_lambda(expr),
        CoreExpr::TyLam { vars, expr, .. } => Some((vars, expr)),
        _ => None,
    }
}

/// Replaces the type variables `subst` maps in every type `expr` names.
pub(super) fn substitute(expr: &mut CoreExpr, subst: &TypeSubst, types: &mut TypeTable) {
    if subst.is_empty() {
        return;
    }
    let recorded = |ty: &mut Option<CoreType>| {
        if let Some(ty) = ty {
            *ty = ty.substitute(subst);
        }
    };
    match expr {
        CoreExpr::TyLam { vars, expr, .. } => {
            let mut inner = subst.clone();
            vars.iter().for_each(|(var, _)| drop(inner.remove(var)));
            // As `CoreType::substitute` does: a variable bound here that a
            // new type names would capture that type's.
            let named: BTreeSet<_> = inner.values().flat_map(CoreType::free_type_vars).collect();
            for (var, _) in vars {
                if named.contains(var) {
                    let fresh = types.fresh_var();
                    inner.insert(*var, CoreType::Var(fresh));
                    *var = fresh;
                }
            }
            return substitute(expr, &inner, types);
        }
        CoreExpr::TyApp { tys, .. } => tys.iter_mut().for_each(|ty| *ty = ty.substitute(subst)),
        CoreExpr::Typed { ty, .. } => *ty = substitute_id(*ty, subst, types),
        CoreExpr::Lam { params, param_types, result_ty, .. } => {
            params.iter_mut().for_each(|param| binder(param, subst, types));
            param_types.iter_mut().for_each(recorded);
            recorded(result_ty);
        }
        CoreExpr::Let { var, .. } | CoreExpr::LetRec { var, .. } => binder(var, subst, types),
        CoreExpr::LetRecGroup { bindings, .. } => {
            bindings.iter_mut().for_each(|(var, _)| binder(var, subst, types));
        }
        CoreExpr::Case { alts, join_ty, .. } => {
            alts.iter_mut().for_each(|alt| pattern(&mut alt.pat, subst, types));
            recorded(join_ty);
        }
        CoreExpr::Handle { handlers, .. } => {
            for CoreHandler { params, param_types, state, state_ty, resume, resume_ty, .. } in
                handlers
            {
                params
                    .iter_mut()
                    .chain(state)
                    .chain([resume])
                    .for_each(|b| binder(b, subst, types));
                param_types.iter_mut().chain([state_ty, resume_ty]).for_each(recorded);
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
    for child in expr.children_mut() {
        substitute(child, subst, types);
    }
}

fn substitute_id(ty: TypeId, subst: &TypeSubst, types: &mut TypeTable) -> TypeId {
    let substituted = types.get(ty).substitute(subst);
    types.intern(substituted)
}

fn binder(binder: &mut CoreBinder, subst: &TypeSubst, types: &mut TypeTable) {
    let Some(old) = binder.ty else {
        return;
    };
    let ty = substitute_id(old, subst, types);
    // A binder whose type stays keeps its rep, whoever chose it.
    if ty != old {
        *binder = CoreBinder::typed(binder.id, binder.name, ty, types);
    }
}

fn pattern(pat: &mut CorePat, subst: &TypeSubst, types: &mut TypeTable) {
    match pat {
        CorePat::Var(var) => binder(var, subst, types),
        CorePat::Con { fields, .. } | CorePat::Tuple(fields) => {
            fields.iter_mut().for_each(|field| pattern(field, subst, types));
        }
        CorePat::Wildcard | CorePat::Lit(_) | CorePat::EmptyList => {}
    }
}
