/// A handle's body runs in a frame of its own.
///
/// Both backends delimit a handled computation by the frame the handle runs
/// in: a perform captures the frames above it, and the clause's value comes
/// back to that frame. Work the body does in that frame itself is outside
/// the delimited part. Natively a perform there skips the handle's prompt;
/// on the VM the clause's value lands where the frame stopped, so the rest
/// of the body runs again with it, or the perform repeats (KI-135). So, as
/// Koka defines `handle`, the body is an action the prompt calls, and the
/// frame does nothing else:
///
/// ```text
/// handle E { … } with body   →   handle E { … } with (λ. body)()
/// ```
///
/// Tail-resumptive handles become direct calls (`evidence_pass`), a body
/// that is already one call needs no action, and neither does one that
/// cannot perform: no call, perform or handle in its frame. A body with a `return`
/// keeps its frame, since the `return` would leave the action instead of
/// the function.
use crate::core::{CoreExpr, type_of::TypeOf};

use super::helpers::{in_frame, returns_from_frame};
use super::tail_resumptive::is_core_handler_tail_resumptive;
use super::type_layers::is_unchecked;

pub fn handle_body_frames(mut expr: CoreExpr, types: &mut TypeOf<'_>) -> CoreExpr {
    frame(types, &mut expr);
    expr
}

fn frame(types: &mut TypeOf<'_>, expr: &mut CoreExpr) {
    types.for_each_child(expr, &mut frame);
    let CoreExpr::Handle { body, effect, handlers, span, .. } = expr else {
        return;
    };
    let calls = |expr: &CoreExpr| {
        matches!(expr, CoreExpr::App { .. } | CoreExpr::Perform { .. } | CoreExpr::Handle { .. })
    };
    if is_core_handler_tail_resumptive(*effect, handlers)
        || is_one_call(body)
        || !in_frame(body, &calls)
        || returns_from_frame(body)
    {
        return;
    }
    let result = types.type_of(body);
    let unchecked = is_unchecked(body);
    // No source position: the debugger hides what the compiler made.
    let action = CoreExpr::Lam {
        params: Vec::new(),
        param_types: Vec::new(),
        result_ty: Some(types.types.get(result).clone()),
        body: std::mem::replace(body, Box::new(CoreExpr::placeholder())),
        span: crate::diagnostics::position::Span::default(),
    };
    let call = CoreExpr::App { func: Box::new(action), args: Vec::new(), span: *span };
    **body = if unchecked { call.unchecked() } else { call };
}

/// `f(a, b)`, with a variable for `f` and nothing to compute in the
/// arguments.
fn is_one_call(expr: &CoreExpr) -> bool {
    matches!(expr.untyped(), CoreExpr::App { func, args, .. }
    if matches!(func.untyped(), CoreExpr::Var { .. })
        && args.iter().all(|arg| {
            matches!(arg.untyped(), CoreExpr::Var { .. } | CoreExpr::Lit(..))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{
        CoreBinder, CoreBinderId, CoreHandler, CoreLit, CoreProgram, passes::lint::types::Globals,
    };
    use crate::diagnostics::position::Span;
    use crate::syntax::symbol::Symbol;

    fn binder(id: u32) -> CoreBinder {
        CoreBinder::new(CoreBinderId(id), Symbol::new(id))
    }

    fn int(n: i64) -> CoreExpr {
        CoreExpr::Lit(CoreLit::Int(n), Span::default())
    }

    fn perform() -> CoreExpr {
        CoreExpr::Perform {
            effect: Symbol::new(900),
            operation: Symbol::new(901),
            args: vec![int(1)],
            span: Span::default(),
        }
    }

    /// `handle Ask { ask(resume, x) -> clause }` around `body`.
    fn handle(body: CoreExpr, clause: CoreExpr) -> CoreExpr {
        CoreExpr::Handle {
            body: Box::new(body),
            effect: Symbol::new(900),
            parameter: None,
            handlers: vec![CoreHandler {
                operation: Symbol::new(901),
                params: vec![binder(2)],
                param_types: vec![None],
                state: None,
                state_ty: None,
                resume: binder(1),
                resume_ty: None,
                body: clause,
                span: Span::default(),
            }],
            span: Span::default(),
        }
    }

    fn resume_x() -> CoreExpr {
        CoreExpr::App {
            func: Box::new(CoreExpr::bound_var(&binder(1), Span::default())),
            args: vec![CoreExpr::bound_var(&binder(2), Span::default())],
            span: Span::default(),
        }
    }

    fn body_of(expr: &CoreExpr) -> &CoreExpr {
        match expr {
            CoreExpr::Handle { body, .. } => body,
            other => panic!("expected a handle, got {other:?}"),
        }
    }

    fn is_action_call(expr: &CoreExpr) -> bool {
        matches!(expr, CoreExpr::App { func, args, .. }
            if args.is_empty() && matches!(func.as_ref(), CoreExpr::Lam { params, .. } if params.is_empty()))
    }

    fn framed(expr: CoreExpr) -> CoreExpr {
        let mut program = CoreProgram::new(Vec::new(), Vec::new());
        handle_body_frames(expr, &mut TypeOf::new(&mut program, &Globals::default()))
    }

    /// `f(1)`: one call with nothing to compute in its arguments.
    fn call_f() -> CoreExpr {
        CoreExpr::App {
            func: Box::new(CoreExpr::bound_var(&binder(3), Span::default())),
            args: vec![int(1)],
            span: Span::default(),
        }
    }

    fn handlers_of(expr: CoreExpr) -> Vec<CoreHandler> {
        match expr {
            CoreExpr::Handle { handlers, .. } => handlers,
            other => panic!("expected a handle, got {other:?}"),
        }
    }

    fn resume_of(arg: CoreExpr) -> CoreExpr {
        CoreExpr::App {
            func: Box::new(CoreExpr::bound_var(&binder(1), Span::default())),
            args: vec![arg],
            span: Span::default(),
        }
    }

    /// A clause that performs its handler's own effect runs outside the
    /// handler, which the tail-resumptive paths, calling it where the perform
    /// was, can't give it (KI-233). A perform of another effect, or of the
    /// same one under a `handle` for it inside the clause, keeps the handler
    /// tail-resumptive.
    #[test]
    fn a_clause_that_performs_its_own_effect_is_not_tail_resumptive_ki233() {
        let ask = Symbol::new(900);
        let other = CoreExpr::Perform {
            effect: Symbol::new(950),
            operation: Symbol::new(951),
            args: Vec::new(),
            span: Span::default(),
        };
        let tr =
            |clause| is_core_handler_tail_resumptive(ask, &handlers_of(handle(int(0), clause)));
        assert!(tr(resume_x()));
        assert!(!tr(resume_of(perform())));
        assert!(tr(resume_of(other)));
        assert!(tr(resume_of(handle(perform(), resume_x()))));
    }

    /// Called where the perform was, `resume` gives back its argument, which
    /// is the clause's value only as its last act. A clause that also resumes
    /// before that needs the rest of the handled code to run each time.
    #[test]
    fn a_clause_that_also_resumes_before_its_last_act_is_not_tail_resumptive_ki339() {
        let let_first = |rhs| CoreExpr::Let {
            var: binder(4),
            rhs: Box::new(rhs),
            body: Box::new(resume_of(CoreExpr::bound_var(&binder(4), Span::default()))),
            span: Span::default(),
        };
        let tr = |clause| {
            is_core_handler_tail_resumptive(Symbol::new(900), &handlers_of(handle(int(0), clause)))
        };
        assert!(tr(let_first(int(1))));
        assert!(!tr(let_first(resume_x())));
        assert!(!tr(resume_of(resume_x())));
    }

    #[test]
    fn a_body_that_performs_or_computes_after_a_call_gets_a_frame() {
        let performs = framed(handle(perform(), int(100)));
        assert!(is_action_call(body_of(&performs)), "{performs:?}");

        let after_call = CoreExpr::PrimOp {
            op: crate::core::CorePrimOp::IAdd,
            args: vec![call_f(), int(1)],
            span: Span::default(),
        };
        let computes = framed(handle(after_call, int(100)));
        assert!(is_action_call(body_of(&computes)), "{computes:?}");
    }

    #[test]
    fn a_tail_resumptive_handle_one_call_or_a_return_keeps_its_body() {
        let tail_resumptive = framed(handle(perform(), resume_x()));
        assert!(matches!(body_of(&tail_resumptive), CoreExpr::Perform { .. }));

        let one_call = framed(handle(call_f(), int(100)));
        assert!(matches!(body_of(&one_call), CoreExpr::App { func, .. }
            if matches!(func.as_ref(), CoreExpr::Var { .. })));

        let with_return = CoreExpr::Let {
            var: binder(4),
            rhs: Box::new(perform()),
            body: Box::new(CoreExpr::Return { value: Box::new(int(0)), span: Span::default() }),
            span: Span::default(),
        };
        let returns = framed(handle(with_return, int(100)));
        assert!(matches!(body_of(&returns), CoreExpr::Let { .. }));
    }
}
