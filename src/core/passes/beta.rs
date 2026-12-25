/// Beta reduction pass.
///
/// Reduces obvious `App(Lam(x, body), arg)` → `body[x := arg]` at the top level.
/// An argument that may have an effect is bound by a `let` instead, and a lambda
/// with a `return` in it stays a call.
///
/// This eliminates the desugaring overhead introduced by lowering
/// (e.g. `|>` pipe always produces `App(f, x)` which may be immediately applied).
use crate::core::{CoreBinder, CoreExpr};
use crate::diagnostics::position::Span;
use crate::shared::opt_bisect;

use super::{
    helpers::{bind_pattern, map_children, returns_from_frame},
    keep,
    type_layers::{part_of, split_types},
};

pub fn beta_reduce(expr: CoreExpr) -> CoreExpr {
    match expr {
        CoreExpr::App { func, args, span } => {
            let func = beta_reduce(*func);
            let args = args.into_iter().map(|arg| part_of(&func, beta_reduce(arg)));
            let args: Vec<_> = args.collect();
            let (func, types) = split_types(func);
            if let CoreExpr::Lam { params, param_types, result_ty, body, span: lambda } = func {
                // @KI-335: once applied, the lambda's `return` would leave the
                // function around the call.
                let returns = args.len() >= params.len() && returns_from_frame(&body);
                // `type_beta` has applied a lambda's own type arguments, and
                // one without any can't be called.
                if returns
                    || types.bind_types()
                    || params.iter().any(|param| keep::keeps(param.id))
                    || !opt_bisect::allow("beta", || {
                        format!(
                            "apply a lambda of {} parameter(s) to {} argument(s)",
                            params.len(),
                            args.len()
                        )
                    })
                {
                    // A debug build keeps a parameter the program named
                    // (0188 S9c): the lambda stays a call, as on the VM, so
                    // the debugger shows its frame, its parameters and each
                    // of its lines as there. A bisected run past its limit
                    // (0190 §13) keeps the call the same way.
                    CoreExpr::App {
                        func: Box::new(types.around(CoreExpr::Lam {
                            params,
                            param_types,
                            result_ty,
                            body,
                            span: lambda,
                        })),
                        args,
                        span,
                    }
                } else if params.len() == args.len() {
                    // Full application: bind all params
                    keep::note_inlined(lambda, span);
                    beta_reduce(bind_arguments(*body, params, args, span))
                } else if args.len() < params.len() {
                    // Partial application: bind provided args, return Lam with remaining
                    let remaining = params[args.len()..].to_vec();
                    let remaining_param_types = if param_types.len() >= args.len() {
                        param_types[args.len()..].to_vec()
                    } else {
                        Vec::new()
                    };
                    // The `let`s go around the new lambda, so an argument runs
                    // now and not at each of its calls.
                    let rest = CoreExpr::Lam {
                        params: remaining,
                        param_types: remaining_param_types,
                        result_ty,
                        body,
                        span,
                    };
                    beta_reduce(bind_arguments(rest, params, args, span))
                } else {
                    // Over-application: apply all params, then apply remaining args
                    let extra_args = args[params.len()..].to_vec();
                    keep::note_inlined(lambda, span);
                    let body = beta_reduce(bind_arguments(*body, params, args, span));
                    beta_reduce(CoreExpr::App { func: Box::new(body), args: extra_args, span })
                }
            } else {
                CoreExpr::App { func: Box::new(types.around(func)), args, span }
            }
        }
        CoreExpr::Lam { .. }
        | CoreExpr::Let { .. }
        | CoreExpr::LetRec { .. }
        | CoreExpr::LetRecGroup { .. }
        | CoreExpr::Case { .. }
        | CoreExpr::Con { .. }
        | CoreExpr::PrimOp { .. }
        | CoreExpr::Return { .. }
        | CoreExpr::Perform { .. }
        | CoreExpr::Handle { .. }
        | CoreExpr::TyLam { .. }
        | CoreExpr::TyApp { .. }
        | CoreExpr::Typed { .. } => map_children(expr, beta_reduce),
        // Atoms are already in normal form.
        other => other,
    }
}

/// `body` with each of `params` given its argument, for a call at `call`.
fn bind_arguments(
    body: CoreExpr,
    params: Vec<CoreBinder>,
    args: Vec<CoreExpr>,
    call: Span,
) -> CoreExpr {
    // @KI-285: substituting every argument ran one with an effect once per read
    // of its parameter, in the order of the reads, or never.
    bind_pattern(body, params.into_iter().zip(args).collect(), call)
}
