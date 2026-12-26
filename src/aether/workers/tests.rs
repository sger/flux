use std::collections::{BTreeMap, HashMap};

use super::{PureImports, WorkerAbi, worker_call};
use crate::compiler::Compiler;
use crate::core::{CoreBinderId, CoreExpr, CorePrimOp, CoreProgram, CoreVarRef};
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
    chosen_with(src, &PureImports::new(), |core, compiler| edit(core, compiler))
}

/// As `chosen_after`, with `imports` as the imported functions a worker may
/// call.
fn chosen_with(
    src: &str,
    imports: &PureImports,
    edit: impl FnOnce(&mut CoreProgram, &mut Compiler),
) -> BTreeMap<String, (Vec<bool>, bool)> {
    let (aether, mut compiler) = native_plan(src);
    let mut core = aether.core;
    assert!(
        !super::choose(&core, &compiler.interner, imports, &Default::default()).is_empty(),
        "nothing to rule out"
    );
    edit(&mut core, &mut compiler);
    let chosen = super::choose(&core, &compiler.interner, imports, &Default::default());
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

const CALLS_NEXT: &str = r#"
fn next(n: Int) -> Int { n + 1 }
fn climb(n: Int, top: Int) -> Int { if n < top { climb(next(n), top) } else { n } }
fn main() with IO { print(climb(1, 9)) }
"#;

/// The workers of `CALLS_NEXT` when `next` is an import, called as
/// `Steps.next`, or as `next` alone if `bare`.
fn chosen_importing_next(imports: &PureImports, bare: bool) -> BTreeMap<String, (Vec<bool>, bool)> {
    chosen_with(CALLS_NEXT, imports, |core, compiler| {
        let next = core
            .defs
            .iter()
            .position(|def| compiler.interner.resolve(def.name) == "next")
            .expect("next");
        let next = core.defs.remove(next);
        let object = compiler.interner.intern("Steps");
        for def in &mut core.defs {
            edit_callees(&mut def.expr, &mut |callee| {
                let CoreExpr::Var { var, span } = callee else { return };
                if var.binder != Some(next.binder.id) {
                    return;
                }
                let (name, span) = (var.name, *span);
                let import = |name| CoreExpr::Var { var: CoreVarRef::unresolved(name), span };
                *callee = if bare {
                    import(name)
                } else {
                    CoreExpr::MemberAccess { object: Box::new(import(object)), member: name, span }
                };
            });
        }
    })
}

#[test]
fn a_call_to_a_pure_import_keeps_a_worker() {
    let qualified = PureImports::from([("Steps.next".to_string(), 1)]);
    let climb = Some(&(vec![true, true], true));
    assert_eq!(chosen_importing_next(&qualified, false).get("climb"), climb);
    let exposed = PureImports::from([("next".to_string(), 1)]);
    assert_eq!(chosen_importing_next(&exposed, true).get("climb"), climb);
}

#[test]
fn an_import_that_may_yield_or_is_not_fully_applied_rules_a_function_out() {
    let none = PureImports::new();
    assert_eq!(chosen_importing_next(&none, false).get("climb"), None);
    assert_eq!(chosen_importing_next(&none, true).get("climb"), None);
    // One argument to a function of two gives a closure, and to a function of
    // none calls what it returns.
    for arity in [0, 2] {
        let other = PureImports::from([("Steps.next".to_string(), arity)]);
        assert_eq!(chosen_importing_next(&other, false).get("climb"), None);
    }
}

#[test]
fn a_function_of_the_program_hides_an_import_of_its_name() {
    // Lowering calls the program's own `next`, which can yield here.
    let exposed = PureImports::from([("next".to_string(), 1)]);
    let chosen = chosen_with(CALLS_NEXT, &exposed, |core, compiler| {
        for def in &mut core.defs {
            if compiler.interner.resolve(def.name) == "next" {
                set_primops(&mut def.expr, CorePrimOp::EventWait);
            }
            edit_callees(&mut def.expr, &mut |callee| {
                if let CoreExpr::Var { var, .. } = callee {
                    var.binder =
                        var.binder.filter(|_| compiler.interner.resolve(var.name) != "next");
                }
            });
        }
    });
    assert_eq!(chosen.get("climb"), None);
}

#[test]
fn a_function_that_returns_a_tuple_is_a_worker() {
    let src = r#"
fn split(n: Int, low: Int) -> (Int, Int) { if n > 9 { split(n - 10, low + 1) } else { (low, n) } }
fn main() with IO { let (a, b) = split(42, 0); print(a + b) }
"#;
    assert_eq!(abi(src, "split"), Some((vec![true, true], false)));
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
    edit_callees(expr, &mut |callee| {
        if let CoreExpr::Var { var, .. } = callee
            && var.binder == Some(from)
        {
            var.binder = Some(to);
        }
    });
}

/// Calls `edit` on the callee of every call in `expr`.
fn edit_callees(expr: &mut CoreExpr, edit: &mut impl FnMut(&mut CoreExpr)) {
    match expr {
        CoreExpr::Lam { body, .. } => edit_callees(body, edit),
        CoreExpr::App { func, args, .. } => {
            edit(func);
            args.iter_mut().for_each(|arg| edit_callees(arg, edit));
        }
        CoreExpr::Let { rhs, body, .. } => {
            edit_callees(rhs, edit);
            edit_callees(body, edit);
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            edit_callees(scrutinee, edit);
            alts.iter_mut().for_each(|alt| edit_callees(&mut alt.rhs, edit));
        }
        CoreExpr::PrimOp { args, .. } => args.iter_mut().for_each(|arg| edit_callees(arg, edit)),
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
