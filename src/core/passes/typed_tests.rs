//! Each pass on typed Core, which the typed lint must still accept after it.

use super::{
    lint::{
        CoreLintError, CoreLintErrorKind,
        type_scope::kept_in_scope,
        types::{Globals, TypeContext, check_definition},
        types_tests::*,
    },
    *,
};
use crate::{
    core::{CoreHandler, CoreLit, CorePrimOp, CoreType, FluxRep, TypeTable},
    syntax::symbol::Symbol,
    types::{TypeVarId, kind::Kind},
};

const B: TypeVarId = A + 1;
const C: TypeVarId = A + 2;

/// What the typed lint finds in `pass`'s output for the program's last
/// definition, and that output.
fn after(program: &CoreProgram, pass: fn(CoreExpr) -> CoreExpr) -> (CoreExpr, Vec<CoreLintError>) {
    let mut program = program.clone();
    after_with_types(&mut program, |expr, _| pass(expr))
}

/// [`after`], for a pass that adds types to the program's table.
fn after_with_types(
    program: &mut CoreProgram,
    pass: impl FnOnce(CoreExpr, &mut TypeTable) -> CoreExpr,
) -> (CoreExpr, Vec<CoreLintError>) {
    after_in(program, |expr, program, _| pass(expr, &mut program.types))
}

/// [`after`], for a pass that reads the rest of the program.
fn after_in(
    program: &mut CoreProgram,
    pass: impl FnOnce(CoreExpr, &mut CoreProgram, &Globals) -> CoreExpr,
) -> (CoreExpr, Vec<CoreLintError>) {
    let index = program.defs.len() - 1;
    let globals = Globals::of(&program.defs);
    let before = program.defs[index].expr.clone();
    let quantified = kept_in_scope(&before, &program.types);
    let errors = |program: &CoreProgram, expr: &CoreExpr| {
        let context = TypeContext::of(program);
        check_definition(&program.defs[index], expr, context, &globals, &quantified, None)
    };
    assert_eq!(errors(program, &before), []);
    let result = pass(before, program, &globals);
    let errors = errors(program, &result);
    (result, errors)
}

/// `(Λa. λx: a. let y: a = x in y)@[Int]`, a definition.
fn identity_at_int() -> Core {
    let mut core = Core::new();
    let (x, y) = (core.binder(1, CoreType::Var(A)), core.binder(2, CoreType::Var(A)));
    let body = Core::bind(y, var(x), core.typed(var(y), CoreType::Var(A)));
    let lambda = Core::lambda(vec![x], CoreType::Var(A), body);
    let at_int = type_app(type_lam(&[A], lambda), vec![CoreType::Int]);
    core.define(0, function(&[CoreType::Int], CoreType::Int), at_int);
    core
}

fn type_lam(vars: &[TypeVarId], expr: CoreExpr) -> CoreExpr {
    let vars = vars.iter().map(|var| (*var, Kind::Type)).collect();
    CoreExpr::TyLam { vars, expr: Box::new(expr), span: s() }
}

fn type_app(expr: CoreExpr, tys: Vec<CoreType>) -> CoreExpr {
    CoreExpr::TyApp { expr: Box::new(expr), tys, span: s() }
}

fn apply_type_lambdas(mut expr: CoreExpr, types: &mut TypeTable) -> CoreExpr {
    type_beta::apply_type_lambdas(&mut expr, types);
    expr
}

/// Every type in the body is the instance's, and so is each binder's
/// representation.
#[test]
fn type_beta_gives_the_body_its_types() {
    let (result, errors) = after_with_types(&mut identity_at_int().0, apply_type_lambdas);
    assert_eq!(errors, []);
    let CoreExpr::Lam { params, body, .. } = &result else { panic!("{result:?}") };
    let CoreExpr::Let { var, .. } = body.as_ref() else { panic!("{body:?}") };
    assert_eq!([params[0].rep, var.rep], [FluxRep::IntRep; 2]);
}

/// A type argument that names a variable the body binds again keeps its own:
/// `Λb. (Λa. Λb. λx: a. x)@[b]` is `Λb. Λc. λx: b. x`.
#[test]
fn type_beta_does_not_capture_a_variable_of_a_type_argument() {
    let mut core = Core::new();
    let x = core.binder(1, CoreType::Var(A));
    let lambda = Core::lambda(vec![x], CoreType::Var(A), var(x));
    let inner = type_lam(&[A], type_lam(&[B], lambda));
    let expr = type_lam(&[B], type_app(inner, vec![CoreType::Var(B)]));
    let forall = |var, ty| CoreType::Forall(vec![(var, Kind::Type)], Box::new(ty));
    let ty = function(&[CoreType::Var(B)], CoreType::Var(B));
    core.define(0, forall(B, forall(C, ty)), expr);
    assert_eq!(after_with_types(&mut core.0, apply_type_lambdas).1, []);
}

/// A variable left behind when its `TyLam` goes is not one inference left
/// unsolved, which could be any type.
#[test]
fn a_type_variable_must_stay_under_its_type_lambda() {
    let forgetful = |expr| match expr {
        CoreExpr::TyApp { expr, .. } => match *expr {
            CoreExpr::TyLam { expr, .. } => *expr,
            expr => expr,
        },
        expr => expr,
    };
    let (_, errors) = after(&identity_at_int().0, forgetful);
    let kinds: Vec<_> = errors.iter().map(|error| error.kind).collect();
    assert_eq!(kinds, [CoreLintErrorKind::EscapedTypeVar]);
}

/// One that was out of scope before the pass is not the pass's doing.
#[test]
fn a_type_variable_already_out_of_scope_is_not_reported_ki341() {
    let mut core = Core::new();
    let (x, y) = (core.binder(1, CoreType::Var(A)), core.binder(2, CoreType::Var(A)));
    let same = |x| Core::lambda(vec![x], CoreType::Var(A), var(x));
    let ty = function(&[CoreType::Var(A)], CoreType::Var(A));
    let helper = core.binder(3, ty);
    let at_int = type_app(type_lam(&[A], same(y)), vec![CoreType::Int]);
    let expr = Core::bind(helper, same(x), at_int);
    core.define(0, function(&[CoreType::Int], CoreType::Int), expr);
    assert_eq!(after_with_types(&mut core.0, apply_type_lambdas).1, []);
}

/// The arms of the inner `case` give what the outer one's do, so that is the
/// type of the result.
#[test]
fn case_of_case_gives_the_result_the_outer_type() {
    let mut core = Core::new();
    let lit = |value| CorePat::Lit(CoreLit::Bool(value));
    let with_type = |expr, ty| match expr {
        CoreExpr::Case { scrutinee, alts, span, .. } => {
            CoreExpr::Case { scrutinee, alts, join_ty: Some(ty), span }
        }
        _ => unreachable!("only a `case` has a join type"),
    };
    let flag = core.binder(1, CoreType::Bool);
    let inner = case(var(flag), vec![(lit(true), None, boolean()), (lit(false), None, var(flag))]);
    let inner = with_type(inner, CoreType::Bool);
    let outer = case(inner, vec![(lit(true), None, int(1)), (lit(false), None, int(2))]);
    let outer = with_type(outer, CoreType::Int);
    let ty = function(&[CoreType::Bool], CoreType::Int);
    core.define(0, ty, Core::lambda(vec![flag], CoreType::Int, outer));

    let (result, errors) = after(&core.0, case_of_case);
    let CoreExpr::Lam { body, .. } = &result else { panic!("{result:?}") };
    assert!(matches!(body.as_ref(), CoreExpr::Case { scrutinee, .. }
        if matches!(scrutinee.as_ref(), CoreExpr::Var { .. })));
    assert_eq!(errors, []);
}

/// Under `--verify-each`, a pass whose output has a wrong type is named.
#[test]
fn verify_each_names_the_pass_that_broke_a_type() {
    let mut core = Core::new();
    core.define(0, CoreType::Int, int(1));
    core.0.lint = lint::LintFlags::COMPILED;
    let scope = PassScope::of(&core.0);
    assert!(check_pass(&core.0, 0, &int(2), "constant_fold", Some(&scope), None).is_ok());
    let error = check_pass(&core.0, 0, &string(), "constant_fold", Some(&scope), None).unwrap_err();
    assert_eq!(error.code(), Some("E998"));
    let message = error.message().unwrap_or_default();
    assert!(message.contains("after `constant_fold`"), "{message}");
}

/// Every compile checks the types after simplification and normalization.
/// Under `--verify-each` a pass is named first, so only the code is checked.
#[test]
fn a_wrong_type_is_reported_without_verify_each() {
    let wrong = || {
        let mut core = Core::new();
        core.define(0, CoreType::Int, string());
        core.0.lint = lint::LintFlags::COMPILED;
        core.0
    };
    let error = simplify_round(&mut wrong(), None, UnusedCalls::Kept).unwrap_err();
    assert_eq!(error.code(), Some("E998"));
    let error = normalize(&mut wrong(), None, &mut 100).unwrap_err();
    assert_eq!(error.code(), Some("E998"));
}

fn ask_ask() -> (Symbol, Symbol) {
    (Symbol::new(900), Symbol::new(901))
}

/// `handle Ask { ask(resume, x) -> clause } with body : Bool`, where `Ask.ask`
/// has the type `∀a. (a) -> Int`. `x` is variable 11 and `resume` variable 10.
fn handling(core: &mut Core, body: CoreExpr, clause: CoreExpr) -> CoreExpr {
    let forall = |ty| CoreType::Forall(vec![(A, Kind::Type)], Box::new(ty));
    core.0.operations.insert(ask_ask(), forall(function(&[CoreType::Var(A)], CoreType::Int)));
    let handler = CoreHandler {
        operation: ask_ask().1,
        params: vec![core.binder(11, CoreType::Var(B))],
        param_types: Vec::new(),
        state: None,
        state_ty: None,
        resume: core.binder(10, function(&[CoreType::Int], CoreType::Bool)),
        resume_ty: None,
        body: clause,
        span: s(),
    };
    let handle = CoreExpr::Handle {
        body: Box::new(body),
        effect: ask_ask().0,
        parameter: None,
        handlers: vec![handler],
        span: s(),
    };
    core.typed(handle, CoreType::Bool)
}

/// `perform Ask.ask@[ty](arg)`
fn ask(arg: CoreExpr, ty: CoreType) -> CoreExpr {
    let perform = CoreExpr::Perform {
        effect: ask_ask().0,
        operation: ask_ask().1,
        args: vec![arg],
        span: s(),
    };
    type_app(perform, vec![ty])
}

/// Where the perform is, `resume` gives back the operation's result, an Int.
/// In the handler it gives the handled code's, a Bool.
#[test]
fn evidence_has_the_type_of_its_operation() {
    let mut core = Core::new();
    let resume = core.binder(10, function(&[CoreType::Int], CoreType::Bool));
    let flag = core.binder(12, CoreType::Bool);
    // `if true { resume(1) } else { resume(2) }`
    let arm =
        |value, pat| (CorePat::Lit(CoreLit::Bool(pat)), None, call(var(resume), vec![int(value)]));
    let clause = case(boolean(), vec![arm(1, true), arm(2, false)]);
    let clause = core.typed(clause, CoreType::Bool);
    let asks = |arg, ty| primop(CorePrimOp::ICmpEq, vec![ask(arg, ty), int(0)]);
    // One perform with a Bool, one with a String.
    let body = Core::bind(flag, asks(boolean(), CoreType::Bool), asks(string(), CoreType::String));
    let expr = handling(&mut core, body, clause);
    core.define(0, CoreType::Bool, expr);

    let (result, errors) = after_in(&mut core.0, |expr, program, _| {
        let (operations, types) = (&program.operations, &mut program.types);
        evidence_pass(expr, &mut 100, &HashSet::new(), operations, types)
    });
    assert_eq!(errors, []);
    let CoreExpr::Let { var, .. } = &result else { panic!("{result:?}") };
    let ty = core.0.types.get(var.ty.expect("evidence has a type"));
    let CoreType::Forall(vars, body) = ty else { panic!("{ty:?}") };
    let int_to_int = function(&[CoreType::Int], CoreType::Int);
    let expected = function(&[int_to_int, CoreType::Var(vars[0].0)], CoreType::Int);
    assert_eq!(body.as_ref(), &expected);
}

/// The action a handle runs has its body's type.
#[test]
fn a_handle_s_action_has_the_type_of_its_body() {
    let mut core = Core::new();
    let is_zero = primop(CorePrimOp::ICmpEq, vec![ask(int(1), CoreType::Int), int(0)]);
    let expr = handling(&mut core, is_zero, boolean());
    core.define(0, CoreType::Bool, expr);

    let (result, errors) = after_in(&mut core.0, |expr, program, globals| {
        handle_body_frames(expr, &mut TypeOf::new(program, globals))
    });
    assert_eq!(errors, []);
    let CoreExpr::Handle { body, .. } = result.untyped() else { panic!("{result:?}") };
    let CoreExpr::App { func, .. } = body.as_ref() else { panic!("{body:?}") };
    assert!(matches!(func.as_ref(), CoreExpr::Lam { result_ty: Some(CoreType::Bool), .. }));
}

/// `half(3) + 1.0` names the call's result, a Float, which is a raw word.
#[test]
fn a_temporary_has_the_type_of_the_value_it_names() {
    let mut core = Core::new();
    let x = core.binder(1, CoreType::Int);
    let float = |value| CoreExpr::Lit(CoreLit::Float(value), s());
    let ty = function(&[CoreType::Int], CoreType::Float);
    let half = core.define(0, ty, Core::lambda(vec![x], CoreType::Float, float(0.5)));
    let sum = primop(CorePrimOp::FAdd, vec![call(var(half), vec![int(3)]), float(1.0)]);
    core.define(2, CoreType::Float, sum);

    let (result, errors) = after_in(&mut core.0, |expr, program, globals| {
        anf_normalize(expr, &mut 100, &mut TypeOf::new(program, globals))
    });
    assert_eq!(errors, []);
    let CoreExpr::Let { var, .. } = &result else { panic!("{result:?}") };
    assert_eq!(core.0.types.get(var.ty.expect("a temporary has a type")), &CoreType::Float);
    assert_eq!(var.rep, FluxRep::FloatRep);
}

/// Where inference let an argument disagree with its parameter, the argument's
/// temporary still disagrees with it. The mark that says so stays at the use.
#[test]
fn a_temporary_keeps_the_mark_of_an_accepted_mismatch() {
    let mut core = Core::new();
    let x = core.binder(1, CoreType::String);
    let ty = function(&[CoreType::String], CoreType::Int);
    let length = core.define(0, ty, Core::lambda(vec![x], CoreType::Int, int(0)));
    let product = primop(CorePrimOp::IMul, vec![int(2), int(3)]);
    let sum = primop(CorePrimOp::IAdd, vec![product, int(1)]);
    core.define(2, CoreType::Int, call(var(length), vec![sum.unchecked()]));

    let (_, errors) = after_in(&mut core.0, |expr, program, globals| {
        anf_normalize(expr, &mut 100, &mut TypeOf::new(program, globals))
    });
    assert_eq!(errors, []);
}

/// The same for the body of a handle, which becomes the result of a call.
#[test]
fn a_handle_s_action_keeps_the_mark_of_an_accepted_mismatch() {
    let mut core = Core::new();
    let sum = primop(CorePrimOp::IAdd, vec![ask(int(1), CoreType::Int), int(0)]);
    let expr = handling(&mut core, sum.unchecked(), boolean());
    core.define(0, CoreType::Bool, expr);

    let (_, errors) = after_in(&mut core.0, |expr, program, globals| {
        handle_body_frames(expr, &mut TypeOf::new(program, globals))
    });
    assert_eq!(errors, []);
}
