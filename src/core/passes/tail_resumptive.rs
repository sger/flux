/// Core-level tail-resumptive handler detection.
///
/// A handler is tail-resumptive when every arm's body terminates with exactly
/// one call to `resume(expr)` as its terminal expression on every code path,
/// and calls it nowhere else.
/// For these handlers, the `evidence_pass` can rewrite Perform/Handle into
/// explicit evidence passing (direct function calls).
use std::collections::HashSet;

use crate::{
    core::{CoreBinderId, CoreExpr, CoreHandler},
    syntax::Identifier,
};

/// Returns `true` if **all** arms of a handler for `effect` are
/// tail-resumptive.
///
/// @KI-233: an arm that performs `effect` itself is not. A clause runs
/// outside its own handler, and the paths for a tail-resumptive handler call
/// the clause where the perform was, under that handler: the clause's perform
/// would reach it again.
pub fn is_core_handler_tail_resumptive(effect: Identifier, handlers: &[CoreHandler]) -> bool {
    handlers
        .iter()
        .all(|h| is_arm_tail_resumptive(h.resume.id, &h.body) && !performs_effect(&h.body, effect))
}

/// Whether `expr` performs `effect` anywhere in it, lambdas included, other
/// than in the body of a `handle` for `effect` inside it, which reaches that
/// handle.
pub fn performs_effect(expr: &CoreExpr, effect: Identifier) -> bool {
    let children: Vec<&CoreExpr> = match expr {
        CoreExpr::Var { .. } | CoreExpr::Lit(..) => Vec::new(),
        CoreExpr::Perform { effect: performed, args, .. } => {
            if *performed == effect {
                return true;
            }
            args.iter().collect()
        }
        CoreExpr::Lam { body, .. } => vec![body],
        CoreExpr::App { func, args, .. } => std::iter::once(func.as_ref()).chain(args).collect(),
        CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => vec![rhs, body],
        CoreExpr::LetRecGroup { bindings, body, .. } => bindings
            .iter()
            .map(|(_, rhs)| rhs.as_ref())
            .chain(std::iter::once(body.as_ref()))
            .collect(),
        CoreExpr::Case { scrutinee, alts, .. } => std::iter::once(scrutinee.as_ref())
            .chain(alts.iter().flat_map(|alt| alt.guard.iter().chain(std::iter::once(&alt.rhs))))
            .collect(),
        CoreExpr::Con { fields: args, .. } | CoreExpr::PrimOp { args, .. } => args.iter().collect(),
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            vec![object]
        }
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => vec![value],
        CoreExpr::Handle { body, effect: handled, parameter, handlers, .. } => {
            std::iter::once(body.as_ref())
                .filter(|_| *handled != effect)
                .chain(parameter.as_deref())
                .chain(handlers.iter().map(|h| &h.body))
                .collect()
        }
    };
    children.into_iter().any(|child| performs_effect(child, effect))
}

/// Whether a clause reads no evidence: it performs nothing, installs no
/// handler and calls nothing but `resume` and `pure_calls`, as any other
/// call could perform. Primops, constructors and lambdas it only builds
/// don't. Aether's `performs_nothing`, over Core, where the prelude's
/// intrinsics are still calls.
pub fn performs_nothing(
    expr: &CoreExpr,
    resume: CoreBinderId,
    pure_calls: &HashSet<Identifier>,
) -> bool {
    let children: Vec<&CoreExpr> = match expr {
        CoreExpr::Var { .. } | CoreExpr::Lit(..) | CoreExpr::Lam { .. } => Vec::new(),
        CoreExpr::Perform { .. } | CoreExpr::Handle { .. } => return false,
        CoreExpr::App { func, args, .. } => {
            let pure_call = matches!(func.untyped(), CoreExpr::Var { var, .. } if pure_calls.contains(&var.name));
            if !is_resume_var(resume, func) && !pure_call {
                return false;
            }
            args.iter().collect()
        }
        CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => vec![rhs, body],
        CoreExpr::LetRecGroup { bindings, body, .. } => bindings
            .iter()
            .map(|(_, rhs)| rhs.as_ref())
            .chain(std::iter::once(body.as_ref()))
            .collect(),
        CoreExpr::Case { scrutinee, alts, .. } => std::iter::once(scrutinee.as_ref())
            .chain(alts.iter().flat_map(|alt| alt.guard.iter().chain(std::iter::once(&alt.rhs))))
            .collect(),
        CoreExpr::Con { fields: args, .. } | CoreExpr::PrimOp { args, .. } => args.iter().collect(),
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            vec![object]
        }
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => vec![value],
    };
    children.into_iter().all(|child| performs_nothing(child, resume, pure_calls))
}

/// Whether every path through a clause ends in one call of `resume`, and
/// `resume` appears nowhere else.
///
/// @KI-339: called where the perform was, `resume` gives back its argument.
/// That is what the clause gives only when it is the last thing it does.
fn is_arm_tail_resumptive(resume_id: CoreBinderId, body: &CoreExpr) -> bool {
    let last = |expr: &CoreExpr| is_arm_tail_resumptive(resume_id, expr);
    let mentions = |expr: &CoreExpr| mentions(resume_id, expr);
    match body.untyped() {
        CoreExpr::App { func, args, .. } => {
            is_resume_var(resume_id, func) && args.len() == 1 && !mentions(&args[0])
        }
        CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
            !mentions(rhs) && last(body)
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            !bindings.iter().any(|(_, rhs)| mentions(rhs)) && last(body)
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            !mentions(scrutinee)
                && alts
                    .iter()
                    .all(|alt| !alt.guard.as_ref().is_some_and(mentions) && last(&alt.rhs))
        }
        // Anything else is conservatively NOT tail-resumptive.
        _ => false,
    }
}

/// Whether `expr` names `resume` anywhere in it. A handler inside it can bind
/// the same `resume` again: a pass that copies a clause keeps its binders.
fn mentions(resume_id: CoreBinderId, expr: &CoreExpr) -> bool {
    let anywhere = |expr: &CoreExpr| mentions(resume_id, expr);
    match expr {
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            let mut clauses = handlers.iter().filter(|h| h.resume.id != resume_id);
            anywhere(body)
                || parameter.as_deref().is_some_and(anywhere)
                || clauses.any(|h| anywhere(&h.body))
        }
        expr => is_resume_var(resume_id, expr) || expr.children().into_iter().any(anywhere),
    }
}

/// Check whether `expr` is a reference to the resume binder.
fn is_resume_var(resume_id: CoreBinderId, expr: &CoreExpr) -> bool {
    matches!(expr.untyped(), CoreExpr::Var { var, .. } if var.binder == Some(resume_id))
}
