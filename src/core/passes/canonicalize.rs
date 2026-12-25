use super::type_layers::split_types;
use crate::core::CoreExpr;

/// Normalize Core call and case administrative shapes before later passes.
///
/// @KI-183: `f(a)(b)` stays two calls. Flux has no partial application, so
/// `f(a)` is a whole call, and merging the two into `f(a, b)` gives `f` more
/// arguments than it takes.
pub fn call_and_case_canonicalize(expr: CoreExpr) -> CoreExpr {
    match expr {
        CoreExpr::App { func, args, span } => {
            let func = call_and_case_canonicalize(*func);
            let args: Vec<CoreExpr> = args.into_iter().map(call_and_case_canonicalize).collect();
            let (func, types) = split_types(func);
            let call = |func: CoreExpr| {
                Box::new(CoreExpr::App { func: Box::new(types.around(func)), args, span })
            };
            match func {
                // A binding under a `TyLam` may name its variables.
                func if types.bind_types() => *call(func),
                CoreExpr::Let { var, rhs, body, span: let_span } => {
                    CoreExpr::Let { var, rhs, body: call(*body), span: let_span }
                }
                CoreExpr::LetRec { var, rhs, body, span: let_span } => {
                    CoreExpr::LetRec { var, rhs, body: call(*body), span: let_span }
                }
                CoreExpr::LetRecGroup { bindings, body, span: let_span } => {
                    CoreExpr::LetRecGroup { bindings, body: call(*body), span: let_span }
                }
                func => *call(func),
            }
        }
        CoreExpr::Case { scrutinee, alts, join_ty, span } => {
            let scrutinee = call_and_case_canonicalize(*scrutinee);
            let alts = alts
                .into_iter()
                .map(|mut alt| {
                    alt.guard = alt.guard.map(call_and_case_canonicalize);
                    alt.rhs = call_and_case_canonicalize(alt.rhs);
                    alt
                })
                .collect();
            let (scrutinee, types) = split_types(scrutinee);
            let case = |scrutinee: CoreExpr| {
                let scrutinee = Box::new(types.around(scrutinee));
                Box::new(CoreExpr::Case { scrutinee, alts, join_ty, span })
            };
            match scrutinee {
                scrutinee if types.bind_types() => *case(scrutinee),
                CoreExpr::Let { var, rhs, body, span: let_span } => {
                    CoreExpr::Let { var, rhs, body: case(*body), span: let_span }
                }
                CoreExpr::LetRec { var, rhs, body, span: let_span } => {
                    CoreExpr::LetRec { var, rhs, body: case(*body), span: let_span }
                }
                CoreExpr::LetRecGroup { bindings, body, span: let_span } => {
                    CoreExpr::LetRecGroup { bindings, body: case(*body), span: let_span }
                }
                scrutinee => *case(scrutinee),
            }
        }
        other => super::helpers::map_children(other, call_and_case_canonicalize),
    }
}
