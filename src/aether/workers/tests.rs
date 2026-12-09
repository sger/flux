use std::collections::{BTreeMap, HashMap};

use super::{WorkerAbi, worker_call};
use crate::compiler::Compiler;
use crate::core::{CoreBinderId, CoreExpr, CorePrimOp, CoreProgram};
use crate::syntax::{lexer::Lexer, parser::Parser};

/// The workers a native plan of `src` picks, by function name, as
/// `(raw parameters, raw result)`, raw of whichever kind. The plan is the
/// compiler's own, since the binders' reps come from its types.
fn workers(src: &str) -> BTreeMap<String, (Vec<bool>, bool)> {
    let (aether, compiler) = native_plan(src);
    named(&aether.core, &aether.workers, &compiler)
}

fn named(
    core: &CoreProgram,
    workers: &super::WorkerMap,
    compiler: &Compiler,
) -> BTreeMap<String, (Vec<bool>, bool)> {
    let names: HashMap<CoreBinderId, String> = core
        .defs
        .iter()
        .map(|def| (def.binder.id, compiler.interner.resolve(def.name).to_string()))
        .collect();
    workers
        .iter()
        .filter_map(|(id, abi)| {
            let params = abi.raw_params.iter().map(Option::is_some).collect();
            Some((names.get(id)?.clone(), (params, abi.raw_result.is_some())))
        })
        .collect()
}

fn native_plan(src: &str) -> (crate::aether::AetherProgram, Compiler) {
    let mut parser = Parser::new(Lexer::new(src));
    let program = parser.parse_program();
    assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
    let mut compiler = Compiler::new_with_interner("<test>", parser.take_interner());
    if let Err(error) = compiler.compile_with_opts(&program, false, false) {
        panic!("the program doesn't compile: {error:?}");
    }
    compiler.enable_raw_int_workers();
    let aether = compiler.lower_aether_report_program(&program, false).expect("it lowers");
    (aether, compiler)
}

/// `choose` again over a native plan's Core after `edit`. The plan's Core
/// is boxed, which leaves a worker's raw parameters `IntRep`, so `choose`
/// sees what it saw before boxing.
fn chosen_after(
    src: &str,
    edit: impl FnOnce(&mut CoreProgram, &Compiler),
) -> BTreeMap<String, (Vec<bool>, bool)> {
    let (aether, compiler) = native_plan(src);
    let mut core = aether.core;
    assert!(
        !super::choose(&core, &compiler.interner, &Default::default()).is_empty(),
        "nothing to rule out"
    );
    edit(&mut core, &compiler);
    let chosen = super::choose(&core, &compiler.interner, &Default::default());
    named(&core, &chosen, &compiler)
}

fn abi(src: &str, name: &str) -> Option<(Vec<bool>, bool)> {
    workers(src).remove(name)
}

#[test]
fn an_int_recursion_is_a_worker_with_a_raw_result() {
    let src = r#"
fn fib(n: Int) -> Int { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }
fn main() with IO { print(fib(10)) }
"#;
    assert_eq!(abi(src, "fib"), Some((vec![true], true)));
    assert_eq!(abi(src, "main"), None, "main is never a worker");
}

/// The kinds of a worker's raw positions, by function name.
fn kinds(src: &str, name: &str) -> Option<WorkerAbi> {
    let (aether, compiler) = native_plan(src);
    aether.workers.iter().find_map(|(id, abi)| {
        let def = aether.core.defs.iter().find(|def| def.binder.id == *id)?;
        (compiler.interner.resolve(def.name) == name).then(|| abi.clone())
    })
}

#[test]
fn a_float_function_is_a_worker_with_double_positions() {
    use crate::core::RawKind::{Float, Int};
    let src = r#"
fn mix(a: Float, b: Float) -> Float { a * 0.5 + b * 0.25 - a }
fn halve(x: Float, n: Int) -> Float { if n == 0 { x } else { halve(x / 2.0, n - 1) } }
fn main() with IO { print(mix(1.5, 2.0)); print(halve(2.5, 3)) }
"#;
    let mix = WorkerAbi { raw_params: vec![Some(Float), Some(Float)], raw_result: Some(Float) };
    assert_eq!(kinds(src, "mix"), Some(mix));
    let halve = WorkerAbi { raw_params: vec![Some(Float), Some(Int)], raw_result: Some(Float) };
    assert_eq!(kinds(src, "halve"), Some(halve));
}

#[test]
fn mutual_tail_calls_keep_raw_results_together() {
    let src = r#"
fn even(n: Int, acc: Int) -> Int { if n == 0 { acc } else { odd(n - 1, acc + 2) } }
fn odd(n: Int, acc: Int) -> Int { if n == 0 { acc } else { even(n - 1, acc - 1) } }
fn main() with IO { print(even(10, 0)) }
"#;
    assert_eq!(abi(src, "even"), Some((vec![true, true], true)));
    assert_eq!(abi(src, "odd"), Some((vec![true, true], true)));
}

#[test]
fn a_tail_call_to_a_function_with_a_tagged_result_keeps_the_result_tagged() {
    // `twice` calls a closure, so it isn't a worker, and `outer`'s tail call
    // to it would stop being one if `outer` unboxed its result.
    let src = r#"
fn twice(f, x: Int) -> Int { f(f(x)) }
fn outer(n: Int) -> Int { if n > 0 { twice(\v -> v + 1, n) } else { n } }
fn main() with IO { print(outer(3)) }
"#;
    assert_eq!(abi(src, "twice"), None, "a closure call can do anything");
    assert_eq!(abi(src, "outer"), None, "a lambda in the body rules it out");
    let src = r#"
fn tagged(n: Int) -> Int with IO { print(n); n }
fn outer(n: Int) -> Int with IO { if n > 0 { tagged(n) } else { n + 1 } }
fn main() with IO { print(outer(3)) }
"#;
    assert_eq!(abi(src, "tagged"), None, "print isn't a primop known not to suspend");
    assert_eq!(abi(src, "outer"), None, "it calls a function that isn't a worker");
}

#[test]
fn a_panic_tail_keeps_the_result_raw() {
    let src = r#"
fn checked(n: Int) -> Int { if n < 0 { panic("negative") } else { n * 2 } }
fn main() with IO { print(checked(3)) }
"#;
    assert_eq!(abi(src, "checked"), Some((vec![true], true)));
}

#[test]
fn a_perform_rules_a_function_out() {
    let src = r#"
effect Ask { ask : (Int) -> Int }
fn asks(n: Int) -> Int with Ask { perform Ask.ask(n) + 1 }
fn main() with IO { print(asks(1) handle Ask { ask(resume, x) -> resume(x) }) }
"#;
    assert_eq!(abi(src, "asks"), None);
}

const FIB: &str = r#"
fn fib(n: Int) -> Int { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }
fn main() with IO { print(fib(10)) }
"#;

#[test]
fn a_name_defined_twice_rules_both_out() {
    // A merged program can define a name in two modules, and LIR resolves
    // calls by name, so a worker call could reach the other one.
    let chosen = chosen_after(FIB, |core, _| {
        let mut twin = core.defs[0].clone();
        twin.binder.id =
            CoreBinderId(core.defs.iter().map(|def| def.binder.id.0).max().unwrap() + 1);
        core.defs.push(twin);
    });
    assert!(chosen.is_empty(), "{chosen:?}");
}

#[test]
fn a_call_to_another_module_rules_a_function_out() {
    // An imported function's binder names no definition of this program.
    let chosen = chosen_after(FIB, |core, compiler| {
        let fib = core
            .defs
            .iter_mut()
            .find(|def| compiler.interner.resolve(def.name) == "fib")
            .expect("fib");
        let own = fib.binder.id;
        rebind_calls(&mut fib.expr, own, CoreBinderId(u32::MAX - 1));
    });
    assert!(!chosen.contains_key("fib"), "{chosen:?}");
}

#[test]
fn a_call_to_a_function_that_can_yield_rules_a_function_out() {
    // @KI-256: `Flow.Event.sync_id` calls the intrinsic `event_wait_id`,
    // whose body is `primop EventWait`; the yield is one call away.
    let src = r#"
fn helper(n: Int) -> Int { n + 1 }
fn caller(n: Int) -> Int { if n < 0 { n } else { helper(n) } }
fn main() with IO { print(caller(1)) }
"#;
    let chosen = chosen_after(src, |core, compiler| {
        let helper = core
            .defs
            .iter_mut()
            .find(|def| compiler.interner.resolve(def.name) == "helper")
            .expect("helper");
        set_primops(&mut helper.expr, CorePrimOp::EventWait);
    });
    assert!(!chosen.contains_key("helper"), "{chosen:?}");
    assert!(!chosen.contains_key("caller"), "{chosen:?}");
}

fn set_primops(expr: &mut CoreExpr, to: CorePrimOp) {
    match expr {
        CoreExpr::PrimOp { op, args, .. } => {
            *op = to;
            args.iter_mut().for_each(|arg| set_primops(arg, to));
        }
        CoreExpr::Lam { body, .. } => set_primops(body, to),
        CoreExpr::Let { rhs, body, .. } => {
            set_primops(rhs, to);
            set_primops(body, to);
        }
        _ => {}
    }
}

fn rebind_calls(expr: &mut CoreExpr, from: CoreBinderId, to: CoreBinderId) {
    if let CoreExpr::App { func, .. } = expr
        && let CoreExpr::Var { var, .. } = func.as_mut()
        && var.binder == Some(from)
    {
        var.binder = Some(to);
    }
    match expr {
        CoreExpr::Lam { body, .. } => rebind_calls(body, from, to),
        CoreExpr::App { func, args, .. } => {
            rebind_calls(func, from, to);
            args.iter_mut().for_each(|arg| rebind_calls(arg, from, to));
        }
        CoreExpr::Let { rhs, body, .. } => {
            rebind_calls(rhs, from, to);
            rebind_calls(body, from, to);
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            rebind_calls(scrutinee, from, to);
            alts.iter_mut().for_each(|alt| rebind_calls(&mut alt.rhs, from, to));
        }
        CoreExpr::PrimOp { args, .. } => {
            args.iter_mut().for_each(|arg| rebind_calls(arg, from, to))
        }
        _ => {}
    }
}

#[test]
fn a_parameter_only_stored_stays_tagged() {
    // `first` only hands `n` back, so a raw `n` would have to be boxed again;
    // `pair` compares `k`, so it is raw there.
    let src = r#"
fn pair(n: Int, k: Int) -> Int { if k > 0 { k } else { first(n, k) } }
fn first(n: Int, k: Int) -> Int { n }
fn main() with IO { print(pair(1, 2)) }
"#;
    assert_eq!(abi(src, "first"), Some((vec![false, false], true)));
    assert_eq!(abi(src, "pair"), Some((vec![false, true], true)));
}

#[test]
fn a_parameter_passed_raw_to_a_worker_is_raw() {
    let src = r#"
fn inc(n: Int) -> Int { n + 1 }
fn relay(n: Int) -> Int { inc(n) }
fn main() with IO { print(relay(1)) }
"#;
    assert_eq!(abi(src, "inc"), Some((vec![true], true)));
    assert_eq!(abi(src, "relay"), Some((vec![true], true)));
}

#[test]
fn a_worker_call_needs_exactly_its_arity() {
    let mut map = super::WorkerMap::new();
    let int = Some(crate::core::RawKind::Int);
    map.insert(CoreBinderId(7), WorkerAbi { raw_params: vec![int, None], raw_result: int });
    assert!(worker_call(&map, Some(CoreBinderId(7)), 2).is_some());
    assert!(worker_call(&map, Some(CoreBinderId(7)), 1).is_none());
    assert!(worker_call(&map, Some(CoreBinderId(7)), 3).is_none());
    assert!(worker_call(&map, None, 2).is_none());
}
