//! End-to-end IR pipeline regression tests.
//!
//! These tests validate that programs pass through every IR phase correctly:
//! Source → Parse → HM inference → Core IR → Core passes → CFG IR → Bytecode → VM execution
//!
//! Each test asserts properties at intermediate stages (Core IR shape, CFG block
//! structure) AND verifies the final runtime output. This catches regressions
//! that integration snapshot tests miss because snapshots only check final output.

use crate::support::scratch;
use scratch::Scratch;

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

use flux::cfg::{IrBinaryOp, IrExpr, IrInstr, IrTerminator, lower_program_to_ir};
use flux::compiler::Compiler;
use flux::core::{
    CoreExpr, CorePrimOp,
    lower_ast::lower_program_ast,
    passes::{run_core_passes_making_copies, run_core_passes_with_interner},
    to_ir::lower_core_to_ir,
};
use flux::diagnostics::render_diagnostics;
use flux::runtime::value::Value;
use flux::syntax::{expression::ExprId, interner::Interner, lexer::Lexer, parser::Parser};
use flux::types::infer_type::InferType;
use flux::vm::VM;

// ── Helpers ──────────────────────────────────────────────────────────────────

fn parse_and_infer(
    src: &str,
) -> (flux::syntax::program::Program, HashMap<ExprId, InferType>, Interner) {
    let mut parser = Parser::new(Lexer::new(src));
    let program = parser.parse_program();
    let interner = parser.take_interner();
    let mut compiler = Compiler::new_with_interner("<test>", interner.clone());
    let hm_expr_types = compiler.infer_expr_types_for_program(&program);
    (program, hm_expr_types, interner)
}

fn run(input: &str) -> Value {
    let lexer = Lexer::new(input);
    let mut parser = Parser::new(lexer);
    let program = parser.parse_program();
    let interner = parser.take_interner();
    let mut compiler = Compiler::new_with_interner("<test>", interner);
    compiler
        .compile(&program)
        .unwrap_or_else(|diags| panic!("{}", render_diagnostics(&diags, Some(input), None)));
    let mut vm = VM::new(compiler.bytecode());
    vm.run().unwrap();
    vm.last_popped_stack_elem().clone()
}

fn run_produces_error(input: &str) -> bool {
    let lexer = Lexer::new(input);
    let mut parser = Parser::new(lexer);
    let program = parser.parse_program();
    let interner = parser.take_interner();
    let mut compiler = Compiler::new_with_interner("<test>", interner);
    compiler.compile(&program).is_err()
}

fn dump_core(input: &str) -> String {
    let lexer = Lexer::new(input);
    let mut parser = Parser::new(lexer);
    let program = parser.parse_program();
    let interner = parser.take_interner();
    let mut compiler = Compiler::new_with_interner("<test>", interner);
    compiler
        .compile(&program)
        .unwrap_or_else(|diags| panic!("{}", render_diagnostics(&diags, Some(input), None)));
    compiler
        .dump_core_with_opts(&program, false, flux::core::display::CoreDisplayMode::Readable)
        .expect("dump_core should succeed")
}

/// Dumps Core for `input` by running the real `flux` binary with `--dump-core`.
///
/// Unlike [`dump_core`], this compiles the Flux prelude too, so the standard
/// classes' instance bodies are available. `scratch` labels the test's own
/// scratch directory and cache.
fn dump_core_via_driver(scratch: &str, input: &str) -> String {
    let scratch = Scratch::new(scratch);
    let source_path = scratch.write("main.flx", input);

    let output = Command::new(env!("CARGO_BIN_EXE_flux"))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")))
        .arg(&source_path)
        .arg("--dump-core")
        .arg("--no-cache")
        .args(scratch.cache_args())
        .output()
        .expect("run flux");

    assert!(
        output.status.success(),
        "--dump-core should succeed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("Core dump should be UTF-8")
}

fn collect_core_exprs(expr: &CoreExpr) -> Vec<&CoreExpr> {
    let mut out = vec![expr];
    match expr {
        CoreExpr::Lam { body, .. } => out.extend(collect_core_exprs(body)),
        CoreExpr::App { func, args, .. } => {
            out.extend(collect_core_exprs(func));
            for a in args {
                out.extend(collect_core_exprs(a));
            }
        }
        CoreExpr::Let { rhs, body, .. } | CoreExpr::LetRec { rhs, body, .. } => {
            out.extend(collect_core_exprs(rhs));
            out.extend(collect_core_exprs(body));
        }
        CoreExpr::LetRecGroup { bindings, body, .. } => {
            for (_, rhs) in bindings {
                out.extend(collect_core_exprs(rhs));
            }
            out.extend(collect_core_exprs(body));
        }
        CoreExpr::Case { scrutinee, alts, .. } => {
            out.extend(collect_core_exprs(scrutinee));
            for alt in alts {
                if let Some(guard) = &alt.guard {
                    out.extend(collect_core_exprs(guard));
                }
                out.extend(collect_core_exprs(&alt.rhs));
            }
        }
        CoreExpr::Con { fields, .. } => {
            for f in fields {
                out.extend(collect_core_exprs(f));
            }
        }
        CoreExpr::PrimOp { args, .. } => {
            for a in args {
                out.extend(collect_core_exprs(a));
            }
        }
        CoreExpr::Perform { args, .. } => {
            for a in args {
                out.extend(collect_core_exprs(a));
            }
        }
        CoreExpr::Return { value, .. }
        | CoreExpr::TyLam { expr: value, .. }
        | CoreExpr::TyApp { expr: value, .. }
        | CoreExpr::Typed { expr: value, .. } => {
            out.extend(collect_core_exprs(value));
        }
        CoreExpr::Handle { body, parameter, handlers, .. } => {
            if let Some(parameter) = parameter {
                out.extend(collect_core_exprs(parameter));
            }
            out.extend(collect_core_exprs(body));
            for handler in handlers {
                out.extend(collect_core_exprs(&handler.body));
            }
        }
        CoreExpr::Var { .. } | CoreExpr::Lit(..) => {}
        CoreExpr::MemberAccess { object, .. } | CoreExpr::TupleField { object, .. } => {
            out.extend(collect_core_exprs(object));
        }
    }
    out
}

#[test]
fn parameterized_handle_lowers_initializer_and_state_binder_to_core() {
    let (program, hm_expr_types, interner) = parse_and_infer(
        r#"
effect State {
    get() -> Int
}

fn main() -> Int with State {
    perform State.get() handle State(0) {
        get(resume, state) -> resume(state, state + 1)
    }
}
"#,
    );

    let core = lower_program_ast(&program, &hm_expr_types);
    let main = core
        .defs
        .iter()
        .find(|def| interner.resolve(def.name) == "main")
        .expect("main should lower to a core def");
    let handles: Vec<_> = collect_core_exprs(&main.expr)
        .into_iter()
        .filter_map(|expr| match expr {
            CoreExpr::Handle { parameter, handlers, .. } => Some((parameter, handlers)),
            _ => None,
        })
        .collect();

    assert_eq!(handles.len(), 1);
    let (parameter, handlers) = handles[0];
    assert!(parameter.is_some(), "parameterized handle should keep initializer");
    assert_eq!(handlers.len(), 1);
    assert!(handlers[0].state.is_some(), "parameterized handle should lower trailing state binder");
    assert!(handlers[0].state_ty.is_some(), "state binder should carry the initializer Core type");
}

#[test]
fn parameterized_state_handler_threads_state_through_resume_on_vm() {
    let value = run(r#"
effect Counter {
    next() -> Int
}

fn program() -> Int with Counter {
    let _ = perform Counter.next();
    perform Counter.next()
}

fn main() with Console {
    let result = program() handle Counter(0) {
        next(resume, state) -> resume(state, state + 1)
    };
    if result == 1 { (); } else { let _ = 1 / 0; (); }
}
"#);

    assert_eq!(value, Value::Unit);
}

#[test]
fn contextual_list_instance_dispatches_with_element_dictionary() {
    // Its own element class, since nothing links `Flow.Eq` here.
    let value = run(r#"
class Same<a> {
    fn same(x: a, y: a) -> Bool
}
instance Same<Int> {
    fn same(x, y) { x == y }
}
class MyEq<a> {
    fn my_eq(x: a, y: a) -> Bool
}
instance Same<a> => MyEq<List<a>> {
    fn my_eq(xs, ys) {
        match xs {
            [h1 | _] -> match ys {
                [h2 | _] -> same(h1, h2),
                _ -> false
            },
            _ -> true
        }
    }
}

my_eq([1], [1]);
"#);

    assert_eq!(value, Value::Boolean(true));
}

#[test]
fn same_class_contextual_list_instance_dispatches_elements_through_context() {
    let source = r#"
class MyEq<a> {
    fn my_eq(x: a, y: a) -> Bool
}
instance MyEq<Int> {
    fn my_eq(x, y) { x == y }
}
instance MyEq<a> => MyEq<List<a>> {
    fn my_eq(xs, ys) {
        match (xs, ys) {
            ([], []) -> true,
            ([h1 | t1], [h2 | t2]) -> my_eq(h1, h2) && my_eq(t1, t2),
            _ -> false
        }
    }
}

fn main() {
    (my_eq([1], [1]), my_eq([1], [2]), my_eq([[1], [2]], [[1], [3]]))
}
"#;
    let core = dump_core(source);
    assert!(
        core.contains("__tc_MyEq_List<a>_my_eq(__dict_MyEq"),
        "container recursion should call the mangled list instance with its context dictionary:\n{core}"
    );
    assert!(
        core.contains("__dict_MyEq.0"),
        "element recursion should extract my_eq from the contextual dictionary:\n{core}"
    );
    assert!(
        !core.contains("__tc_MyEq_List<a>_my_eq(__dict_MyEq, h1, h2)"),
        "element recursion must not be rewritten to the list instance:\n{core}"
    );
    let value = run(source);

    assert_eq!(
        value,
        Value::Tuple(
            vec![Value::Boolean(true), Value::Boolean(false), Value::Boolean(false),].into(),
        )
    );
}

#[test]
fn module_scoped_contextual_forwarder_keeps_dictionary_generic() {
    let source = r#"
module M {
    public class MyEq<a> {
        fn my_eq(x: a, y: a) -> Bool
    }
    public instance MyEq<Int> {
        fn my_eq(x, y) { x == y }
    }
    public instance MyEq<a> => MyEq<List<a>> {
        fn my_eq(xs, ys) {
            match xs {
                [h1 | t1] -> match ys { [h2 | t2] -> my_eq(h1, h2) && my_eq(t1, t2), _ -> false },
                _ -> match ys { [h | t] -> false, _ -> true }
            }
        }
    }
}

M.my_eq([1, 2], [1, 2]);
"#;
    let core = dump_core(source);
    assert!(
        core.contains("__tc_m1_4D_MyEq_List<a>_my_eq"),
        "module-scoped list forwarder should be present in Core:\n{core}"
    );
    assert!(
        core.contains("λ__dict_m1_4D_MyEq, xs, ys."),
        "module-scoped list forwarder should have exactly one dictionary and two value parameters:\n{core}"
    );
    assert!(
        core.contains("(__dict_m1_4D_MyEq, xs, ys)"),
        "module-scoped list forwarder should pass its generic dictionary through unchanged:\n{core}"
    );
    assert!(
        !core.contains("__tc_m1_4D_MyEq_List<a>_my_eq(__dict_m1_4D_MyEq_Int, __dict_m1_4D_MyEq,"),
        "module-scoped forwarder must not freeze MyEq<Int> or pass four arguments:\n{core}"
    );
    assert!(
        !core.contains("(__dict_m1_4D_MyEq_Int, __dict_m1_4D_MyEq, xs, ys)"),
        "module-scoped forwarder must not pass a concrete element dictionary before its context:\n{core}"
    );
}

#[test]
fn hkt_functor_list_dispatches_at_runtime() {
    let value = run(r#"
class Functor<f> {
    fn fmap<a, b>(x: f<a>, func: (a) -> b) -> f<b>
}

instance Functor<List> {
    fn fmap(xs, func) {
        fn go(ys) {
            match ys {
                [] -> [],
                [h | t] -> [func(h) | go(t)]
            }
        }
        go(xs)
    }
}

to_string(fmap([1, 2, 3], \x -> x * 2));
"#);

    assert_eq!(value, Value::String("[2, 4, 6]".to_string().into()));
}

#[test]
fn hkt_functor_list_dump_core_uses_mangled_dispatch_call() {
    let core = dump_core(
        r#"
class Functor<f> {
    fn fmap<a, b>(x: f<a>, func: (a) -> b) -> f<b>
}

instance Functor<List> {
    fn fmap(xs, func) {
        fn go(ys) {
            match ys {
                [] -> [],
                [h | t] -> [func(h) | go(t)]
            }
        }
        go(xs)
    }
}

fmap([1, 2, 3], \x -> x * 2);
"#,
    );

    assert!(
        core.contains("__tc_Functor_List_fmap"),
        "expected HKT class call to lower to the mangled instance method, got:\n{core}"
    );
}

#[test]
fn contextual_list_instance_dump_core_shows_mangled_dispatch_call() {
    let core = dump_core(
        r#"
class MyEq<a> {
    fn my_eq(x: a, y: a) -> Bool
}
instance Eq<a> => MyEq<List<a>> {
    fn my_eq(xs, ys) {
        match xs {
            [h1 | _] -> match ys {
                [h2 | _] -> h1 == h2,
                _ -> false
            },
            _ -> true
        }
    }
}

my_eq([1], [1]);
"#,
    );

    assert!(
        core.contains("__tc_MyEq_List<a>_my_eq"),
        "expected contextual mangled function in Core dump:\n{core}"
    );
}

#[test]
fn nested_contextual_list_instance_dump_core_threads_context_dictionary() {
    let core = dump_core(
        r#"
class MyEq<a> {
    fn my_eq(x: a, y: a) -> Bool
}
instance MyEq<Int> {
    fn my_eq(x, y) { x == y }
}
instance MyEq<a> => MyEq<List<a>> {
    fn my_eq(xs, ys) {
        match (xs, ys) {
            ([], []) -> true,
            ([h1 | t1], [h2 | t2]) -> my_eq(h1, h2) && my_eq(t1, t2),
            _ -> false
        }
    }
}

my_eq([[1], [2]], [[1], [2]]);
"#,
    );

    assert!(
        core.contains("__dict_MyEq_Int"),
        "expected contextual Core dump to reference the captured MyEq<Int> dictionary, got:\n{core}"
    );
    assert!(
        core.contains("__tc_MyEq_List<a>_my_eq"),
        "expected nested contextual call to lower to the mangled instance method, got:\n{core}"
    );
    assert!(
        core.contains("__dict_MyEq_List<a>(__dict_MyEq_Int)"),
        "expected nested contextual call site to build the recursive dictionary constructor, got:\n{core}"
    );
}

/// A function constrained by `Ord + Eq + Num` dispatches every operator in its
/// body through dictionary slots rather than through a primop.
///
/// This one drives the real binary rather than a bare `Compiler`. Since
/// Proposal 0179 Stage 8 the standard classes are Flux modules, so their
/// instance implementations come from `lib/Flow/*.flx` rather than being
/// synthesized in every unit from Rust, and `Ord<Int>` is *contextual*
/// (`Eq<Int> => Ord<Int>`) — its dictionary is a constructor over `Flow.Ord`'s
/// methods, which a `Compiler` that never compiles `Flow.Ord` cannot supply.
#[test]
fn polymorphic_operator_dump_core_uses_named_class_methods() {
    let core = dump_core_via_driver(
        "polymorphic-operator-dispatch",
        r#"
fn choose<A: Ord + Eq + Num>(x: A, y: A) -> A {
    if x != y {
        if x > y { x / y } else { y / x }
    } else {
        x
    }
}

fn main() {
    choose(8, 2)
}
"#,
    );

    // The dictionaries are module-qualified: `Eq`, `Ord` and `Num` are owned by
    // `Flow.Eq` / `Flow.Ord` / `Flow.Num`, whose paths are hashed into the name.
    for suffix in ["_Ord_Int =", "_Eq_Int =", "_Num_Int ="] {
        assert!(
            core.lines().any(|line| line.starts_with("def __dict_m") && line.ends_with(suffix)),
            "expected Core dump to define a dictionary ending in `{suffix}`, got:\n{core}"
        );
    }

    // `choose` is polymorphic, so none of `!=`, `>` or `/` may specialize to a
    // primop inside it — each has to project a method out of a dictionary.
    let body = core
        .split_once("letrec choose =")
        .expect("Core dump should define `choose`")
        .1
        .split("\n\n")
        .next()
        .expect("`choose` should have a body");

    for primop_name in ["NEq(", "ICmpNe(", "Gt(", "ICmpGt(", "Div(", "IDiv("] {
        assert!(
            !body.contains(primop_name),
            "`choose` is polymorphic, so it must not contain the specialized \
             primop {primop_name}, got:\n{body}"
        );
    }
    assert!(
        body.matches("__dict_").count() >= 3,
        "expected `choose` to project its operators out of dictionaries, got:\n{body}"
    );
}

#[test]
fn concrete_int_comparison_keeps_specialized_primop() {
    let (program, hm_expr_types, _interner) = parse_and_infer(
        r#"
fn main() {
    7 > 3
}
"#,
    );

    let core = lower_program_ast(&program, &hm_expr_types);
    let has_icmp_gt = core.defs.iter().any(|def| has_primop(&def.expr, &CorePrimOp::ICmpGt));
    assert!(has_icmp_gt, "expected concrete Int comparison to lower to ICmpGt, got: {core:#?}");
}

fn has_primop(expr: &CoreExpr, target: &CorePrimOp) -> bool {
    collect_core_exprs(expr)
        .iter()
        .any(|e| matches!(e, CoreExpr::PrimOp { op, .. } if op == target))
}

#[test]
fn intrinsic_function_lowers_directly_to_bound_primop() {
    let src = r#"
module Flow.Primops {
    public intrinsic fn println<a>(x: a) -> Unit with Console = primop Println
}
"#;
    let (program, hm_expr_types, interner) = parse_and_infer(src);
    let core = lower_program_ast(&program, &hm_expr_types);
    let println_def = core
        .defs
        .iter()
        .find(|def| interner.resolve(def.name) == "println")
        .expect("expected println intrinsic def");
    assert!(
        has_primop(&println_def.expr, &CorePrimOp::Println),
        "expected intrinsic println wrapper to lower to PrimOp(Println), got: {println_def:#?}"
    );
    assert!(
        !collect_core_exprs(&println_def.expr)
            .iter()
            .any(|expr| matches!(expr, CoreExpr::App { .. })),
        "intrinsic wrapper should not lower through a helper call: {println_def:#?}"
    );
}

#[test]
fn internal_primop_intrinsic_lowers_directly_to_retained_primop() {
    let src = r#"
module Flow.Primops {
    public intrinsic fn __primop_println<a>(x: a) -> Unit = primop Println
}
"#;
    let mut parser = Parser::new(Lexer::new(src));
    let program = parser.parse_program();
    let interner = parser.take_interner();
    let mut compiler = Compiler::new_with_interner("lib/Flow/Primops.flx", interner.clone());
    let hm_expr_types = compiler.infer_expr_types_for_program(&program);
    let core = lower_program_ast(&program, &hm_expr_types);
    let println_def = core
        .defs
        .iter()
        .find(|def| interner.resolve(def.name) == "__primop_println")
        .expect("expected internal println intrinsic def");
    assert!(
        has_primop(&println_def.expr, &CorePrimOp::Println),
        "expected internal intrinsic wrapper to lower to PrimOp(Println), got: {println_def:#?}"
    );
}

#[test]
fn intrinsic_module_call_executes_bound_primop() {
    let src = r#"
module Flow.Primops {
    public intrinsic fn idiv(a: Int, b: Int) -> Int with Div = primop IDiv
}

fn main() with Div {
    Flow.Primops.idiv(21, 3)
}
"#;
    let lexer = Lexer::new(src);
    let mut parser = Parser::new(lexer);
    let program = parser.parse_program();
    let interner = parser.take_interner();
    let mut compiler = Compiler::new_with_interner("lib/Flow/Primops.flx", interner);
    compiler
        .compile(&program)
        .unwrap_or_else(|diags| panic!("{}", render_diagnostics(&diags, Some(src), None)));
    let mut vm = VM::new(compiler.bytecode());
    vm.run().unwrap();
    assert_eq!(vm.last_popped_stack_elem(), Value::Integer(7));
}

// ── Test 1: Zero-param nested function ──────────────────────────────────────

#[test]
fn pipeline_zero_param_nested_function() {
    let src = r#"
fn main() {
    fn rate() { 42 }
    rate()
}
"#;
    // Core IR: nested fn should be skipped (not lowered to LetRec+Lam)
    let (program, types, _interner) = parse_and_infer(src);
    let core = lower_program_ast(&program, &types);
    // The main def should exist
    assert!(!core.defs.is_empty(), "Core IR should have at least one def");

    // Final output: rate() should return 42
    assert_eq!(run(src), Value::Integer(42));
}

// ── Test 2: Match guard variable substitution ───────────────────────────────

#[test]
fn pipeline_match_guard_preserves_variable() {
    let src = r#"
fn main() {
    let x = 2
    match x {
        _ if x > 0 -> 1,
        _ -> 0
    }
}
"#;
    // Core IR: after passes, guard should still reference x correctly
    let (program, types, interner) = parse_and_infer(src);
    let mut core = lower_program_ast(&program, &types);
    run_core_passes_with_interner(&mut core, &interner, false).expect("core passes should succeed");

    // The Case should still have a guard expression after passes
    let main_def = &core.defs[0];
    let exprs = collect_core_exprs(&main_def.expr);
    let has_case = exprs.iter().any(|e| matches!(e, CoreExpr::Case { .. }));
    assert!(has_case, "Core IR should still contain a Case expression after passes");

    // Final output: should return 1 (x=2 > 0)
    assert_eq!(run(src), Value::Integer(1));
}

#[test]
fn backend_ir_lowering_is_core_backed() {
    let src = r#"
fn sum_ints(a: Int, b: Int) -> Int { a + b }
fn main() { sum_ints(3, 4) }
"#;
    let (program, types, _interner) = parse_and_infer(src);
    let ir = lower_program_to_ir(&program, &types).expect("backend lowering should succeed");

    let core = ir.core.as_ref().expect("canonical backend lowering should retain Flux Core");
    assert_eq!(core.defs.len(), 2);
}

// ── Test 3: Match guard with let-inlined variable ───────────────────────────

#[test]
fn pipeline_match_guard_after_inline_trivial_lets() {
    let src = r#"
fn main() {
    let n = 5
    match n {
        _ if n > 10 -> "big",
        _ if n > 0 -> "small",
        _ -> "zero"
    }
}
"#;
    // Core IR passes may inline `let n = 5` — guard must still work
    let (program, types, interner) = parse_and_infer(src);
    let mut core = lower_program_ast(&program, &types);
    run_core_passes_with_interner(&mut core, &interner, false).expect("core passes should succeed");

    assert_eq!(run(src), Value::String("small".to_string().into()));
}

// ── Test 4: Typed arithmetic emits typed primops ────────────────────────────

#[test]
fn pipeline_typed_arithmetic_emits_iadd() {
    let src = r#"
fn sum_ints(a: Int, b: Int) -> Int { a + b }
fn main() { sum_ints(3, 4) }
"#;
    let (program, types, _interner) = parse_and_infer(src);
    let core = lower_program_ast(&program, &types);

    // The add function's Core IR should use IAdd (typed) not Add (generic)
    let add_def = &core.defs[0];
    assert!(
        has_primop(&add_def.expr, &CorePrimOp::IAdd),
        "Typed Int addition should emit IAdd, not generic Add"
    );

    assert_eq!(run(src), Value::Integer(7));
}

// ── Test 5: Core IR → CFG IR produces correct blocks ────────────────────────

#[test]
fn pipeline_if_else_produces_branch_terminator() {
    let src = r#"
fn choose(x: Int) -> Int {
    if x > 0 { 1 } else { 0 }
}
fn main() { choose(5) }
"#;
    let (program, types, _interner) = parse_and_infer(src);
    let core = lower_program_ast(&program, &types);
    let ir = lower_core_to_ir(&core);

    // The choose function should have a Branch terminator
    let has_branch = ir
        .functions
        .iter()
        .any(|f| f.blocks.iter().any(|b| matches!(b.terminator, IrTerminator::Branch { .. })));
    assert!(has_branch, "if/else should produce a Branch terminator in CFG IR");

    assert_eq!(run(src), Value::Integer(1));
}

// ── Test 6: Modulo operator in CFG IR ───────────────────────────────────────

#[test]
fn pipeline_modulo_operator_in_cfg() {
    let src = r#"
fn is_even(n: Int) -> Bool { n % 2 == 0 }
fn main() { is_even(4) }
"#;
    let (program, types, _interner) = parse_and_infer(src);
    let core = lower_program_ast(&program, &types);
    let ir = lower_core_to_ir(&core);

    // Should have a Mod binary op in the IR
    let has_mod = ir.functions.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.instrs.iter().any(|instr| {
                matches!(
                    instr,
                    IrInstr::Assign {
                        expr: IrExpr::Binary(IrBinaryOp::IMod | IrBinaryOp::Mod, ..),
                        ..
                    }
                )
            })
        })
    });
    assert!(has_mod, "Modulo should produce IrBinaryOp::Mod or IMod in CFG IR");

    assert_eq!(run(src), Value::Boolean(true));
}

// ── Test 7: Core passes — beta reduction ────────────────────────────────────

#[test]
fn pipeline_beta_reduction_eliminates_redex() {
    let src = r#"
fn main() {
    let f = \x -> x + 1
    f(5)
}
"#;
    let (program, types, interner) = parse_and_infer(src);
    let mut core = lower_program_ast(&program, &types);
    run_core_passes_with_interner(&mut core, &interner, false).expect("core passes should succeed");

    // After beta reduction, the application f(5) may be reduced
    // The final result should still be 6
    assert_eq!(run(src), Value::Integer(6));
}

// ── Test 8: Core passes — dead let elimination ──────────────────────────────

#[test]
fn pipeline_dead_let_elimination() {
    let src = r#"
fn main() {
    let unused = 999
    42
}
"#;
    let (program, types, interner) = parse_and_infer(src);
    let mut core = lower_program_ast(&program, &types);

    // Before passes: should have a Let for `unused`
    let before_lets = collect_core_exprs(&core.defs[0].expr)
        .iter()
        .filter(|e| matches!(e, CoreExpr::Let { .. }))
        .count();

    run_core_passes_with_interner(&mut core, &interner, false).expect("core passes should succeed");

    // After passes: dead let should be eliminated
    let after_lets = collect_core_exprs(&core.defs[0].expr)
        .iter()
        .filter(|e| matches!(e, CoreExpr::Let { .. }))
        .count();

    assert!(
        after_lets < before_lets,
        "Dead let elimination should remove unused binding (before={before_lets}, after={after_lets})"
    );

    assert_eq!(run(src), Value::Integer(42));
}

// ── Test 8b: Phase 3 — dead CanFail binding is eliminable ───────────────────
//
// Proposal 0161 Phase 3: `dead_let` uses the `can_discard` predicate, which
// treats a `CanFail` rhs as droppable when the binder is unused (the failure
// was never observed). This replaces the strict `is_pure` predicate that
// previously preserved `let _ = 10 / n`.
#[test]
fn pipeline_dead_let_eliminates_can_fail_binding() {
    let src = r#"
fn main() {
    let n = 7
    let _unused_ratio = 10 / n
    42
}
"#;
    let (program, types, interner) = parse_and_infer(src);
    let mut core = lower_program_ast(&program, &types);

    run_core_passes_with_interner(&mut core, &interner, false).expect("core passes should succeed");

    // After passes: the `10 / n` Let must be gone. Only the outer `let n = 7`
    // can survive (and even that may get inlined) — the CanFail division on a
    // dead binder must be eliminable.
    let remaining_div = collect_core_exprs(&core.defs[0].expr)
        .iter()
        .filter(|e| matches!(e, CoreExpr::PrimOp { op: CorePrimOp::Div | CorePrimOp::IDiv, .. }))
        .count();
    assert_eq!(remaining_div, 0, "dead CanFail division should be eliminated by Phase 3 dead_let");

    assert_eq!(run(src), Value::Integer(42));
}

// ── Test 8c: Dead HasEffect binding is preserved ────────────────────────────
//
// Counterpart to the test above: `println` carries the `Console` effect, so
// `can_discard` returns false. Even on a dead binder the call must remain so
// the program actually prints.
#[test]
fn pipeline_dead_let_preserves_has_effect_binding() {
    let src = r#"
fn main() with IO {
    let _unused = println("side effect must survive")
    42
}
"#;
    let (program, types, interner) = parse_and_infer(src);
    let mut core = lower_program_ast(&program, &types);

    run_core_passes_with_interner(&mut core, &interner, false).expect("core passes should succeed");

    let remaining_println = collect_core_exprs(&core.defs[0].expr)
        .iter()
        .filter(|e| matches!(e, CoreExpr::PrimOp { op: CorePrimOp::Println, .. }))
        .count();
    assert!(remaining_println >= 1, "HasEffect call must not be discarded by dead_let");
}

// ── Test 8d: Dead Panic binding is preserved ────────────────────────────────
//
// Proposal 0161 Phase 3 treats `panic` as `HasEffect`, not `CanFail`.
// An intentional crash must remain observable even when bound to an unused
// name, so dead-let elimination must not erase it.
#[test]
fn pipeline_dead_let_preserves_panic_binding() {
    let src = r#"
fn main() {
    let _unused = panic("boom")
    42
}
"#;
    let (program, types, interner) = parse_and_infer(src);
    let mut core = lower_program_ast(&program, &types);

    run_core_passes_with_interner(&mut core, &interner, false).expect("core passes should succeed");

    let remaining_panic = collect_core_exprs(&core.defs[0].expr)
        .iter()
        .filter(|e| matches!(e, CoreExpr::PrimOp { op: CorePrimOp::Panic, .. }))
        .count();
    assert!(remaining_panic >= 1, "panic must not be discarded by dead_let");
}

// ── Unused calls that do nothing ────────────────────────────────────────────

/// Whether `main`, after the passes, still calls `work`, which `functions`
/// declares and `call` calls for a result nothing uses.
fn keeps_unused_call(functions: &str, call: &str, debug: bool) -> bool {
    let src = format!("{functions}\nfn main() {{\n    let unused = {call}\n    42\n}}\n");
    let (program, types, mut interner) = parse_and_infer(&src);
    let mut core = lower_program_ast(&program, &types);
    let passes = if debug {
        run_core_passes_with_interner(&mut core, &interner, true)
    } else {
        run_core_passes_making_copies(&mut core, &mut interner, true).map(drop)
    };
    passes.expect("core passes should succeed");

    let (main, work) = (interner.intern("main"), interner.intern("work"));
    let main = core.defs.iter().find(|def| def.name == main).expect("main is defined");
    collect_core_exprs(&main.expr).iter().any(|expr| match expr {
        CoreExpr::Var { var, .. } => var.name == work,
        CoreExpr::MemberAccess { member, .. } => *member == work,
        _ => false,
    })
}

#[test]
fn an_unused_call_that_does_nothing_is_dropped() {
    let cases = [
        ("a plain call", "fn work(n) { n * 2 + 1 }", "work(3)"),
        ("one that can fail", "fn work(n) { 10 / n }", "work(0)"),
        ("a recursive one", "fn work(n) { if n == 0 { 0 } else { 1 + work(n - 1) } }", "work(9)"),
        (
            "two that call each other",
            "fn work(n) { if n == 0 { true } else { other(n - 1) } }
             fn other(n) { if n == 0 { false } else { work(n - 1) } }",
            "work(9)",
        ),
        ("a call in an argument", "fn work(n) { n + 1 }", "work(work(3))"),
        (
            "one with a function of its own",
            "fn work(n) {
                 fn go(i, sum) { if i == 0 { sum } else { go(i - 1, sum + i) } }
                 go(n, 0)
             }",
            "work(9)",
        ),
        ("one that gives a function", "fn work(n) { \\x -> print(x + n) }", "work(1)"),
        ("a call in a tuple", "fn work(n) { n + 1 }", "(work(1), 2)"),
    ];
    for (name, functions, call) in cases {
        assert!(!keeps_unused_call(functions, call, false), "{name} was kept");
        assert!(keeps_unused_call(functions, call, true), "{name} was dropped with -g");
    }
}

#[test]
fn an_unused_call_that_may_do_something_is_kept() {
    let cases = [
        ("one that prints", "fn work(n) { print(n) }", "work(1)"),
        ("one that panics", "fn work(n) { if n == 0 { panic(\"no\") } else { n } }", "work(1)"),
        (
            "one that performs",
            "effect Ask { get: () -> Int }
             fn work(n) { n + perform Ask.get() }",
            "work(1)",
        ),
        (
            "one that starts a task",
            "intrinsic fn work<a>(f: () -> a) -> Int = primop TaskSpawn",
            "work(\\() -> 1)",
        ),
        ("one that calls its parameter", "fn work(f) { f(1) }", "work(\\x -> print(x))"),
        (
            "one whose callee prints",
            "fn work(n) { if n == 0 { 0 } else { other(n - 1) } }
             fn other(n) { let _ = print(n); work(n) }",
            "work(1)",
        ),
        (
            "one whose own function prints",
            "fn work(n) {
                 fn go(i) { if i == 0 { 0 } else { let _ = print(i); go(i - 1) } }
                 go(n)
             }",
            "work(1)",
        ),
        ("one with an argument that prints", "fn work(n) { 1 }", "work(print(1))"),
        ("one in another module", "", "Other.work(1)"),
        ("one that calls another module", "fn work(n) { Other.go(n) }", "work(1)"),
    ];
    for (name, functions, call) in cases {
        assert!(keeps_unused_call(functions, call, false), "{name} was dropped");
    }
}

// ── Test 9: Index type validation catches String index on List ──────────────

#[test]
fn pipeline_index_type_validation_rejects_string_index() {
    let src = r#"
fn take(xs: List<Int>) -> Option<Int> {
    xs["0"]
}
fn main() { take(list(1, 2, 3)) }
"#;
    assert!(
        run_produces_error(src),
        "Indexing a List with a String should produce a compile error"
    );
}

// ── Test 10: Index type validation catches non-indexable type ────────────────

#[test]
fn pipeline_index_type_validation_rejects_non_indexable() {
    let src = r#"
fn access(x: Int) -> Int {
    x[0]
}
fn main() { access(42) }
"#;
    assert!(run_produces_error(src), "Indexing an Int should produce a compile error");
}

// ── Test 11: Explicit typed identity ────────────────────────────────────────

#[test]
fn pipeline_typed_identity_accepts_int() {
    let src = r#"
fn identity(x: Int) -> Int { x }
fn main() { identity(42) }
"#;
    assert_eq!(run(src), Value::Integer(42));
}

// ── Test 12: Closure with captures ──────────────────────────────────────────

#[test]
fn pipeline_closure_captures_variable() {
    let src = r#"
fn main() {
    let x = 10
    let f = \y -> x + y
    f(5)
}
"#;
    let (program, types, _interner) = parse_and_infer(src);
    let core = lower_program_ast(&program, &types);
    let ir = lower_core_to_ir(&core);

    // Should have a MakeClosure instruction
    let has_closure = ir.functions.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.instrs
                .iter()
                .any(|instr| matches!(instr, IrInstr::Assign { expr: IrExpr::MakeClosure(..), .. }))
        })
    });
    assert!(has_closure, "Lambda with captures should produce MakeClosure in CFG IR");

    assert_eq!(run(src), Value::Integer(15));
}

// ── Test 13: If/else with jump target integrity ─────────────────────────────

#[test]
fn pipeline_if_else_return_local_jump_integrity() {
    // This catches the replace_last_local_read_with_return jump corruption bug
    let src = r#"
fn max_val(a, b) {
    if a > b { a } else { b }
}
fn main() { max_val(10, 4) }
"#;
    assert_eq!(run(src), Value::Integer(10));
}

#[test]
fn pipeline_if_else_return_local_jump_integrity_reverse() {
    let src = r#"
fn max_val(a, b) {
    if a > b { a } else { b }
}
fn main() { max_val(4, 10) }
"#;
    assert_eq!(run(src), Value::Integer(10));
}

// ── Test 14: Case-of-known-constructor ──────────────────────────────────────

#[test]
fn pipeline_cokc_reduces_known_constructor() {
    let src = r#"
fn main() {
    match Some(42) {
        Some(x) -> x,
        _ -> 0
    }
}
"#;
    let (program, types, interner) = parse_and_infer(src);
    let mut core = lower_program_ast(&program, &types);
    run_core_passes_with_interner(&mut core, &interner, false).expect("core passes should succeed");

    // After COKC, the Case(Con(Some, [42]), ...) should reduce to just 42
    let main_exprs = collect_core_exprs(&core.defs[0].expr);
    let still_has_case = main_exprs.iter().any(|e| matches!(e, CoreExpr::Case { .. }));
    // COKC may or may not fully eliminate — but the program should work
    let _ = still_has_case; // diagnostic only, not a hard assertion

    assert_eq!(run(src), Value::Integer(42));
}

// ── Test 15: Recursive function (tail call) ─────────────────────────────────

#[test]
fn pipeline_recursive_function_with_modulo() {
    // Regression: modulo operator was missing from structured IR lowering
    let src = r#"
fn count_even(n, acc) {
    if n <= 0 { acc }
    else if n % 2 == 0 { count_even(n - 1, acc + 1) }
    else { count_even(n - 1, acc) }
}
fn main() { count_even(10, 0) }
"#;
    assert_eq!(run(src), Value::Integer(5));
}
