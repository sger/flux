#![cfg(feature = "llvm")]

use crate::support::scratch;
use scratch::Scratch;

use std::{collections::HashMap, fs, process::Command};

use flux::{
    aether::lower_core_to_aether_program,
    compiler::Compiler,
    core::{CorePrimOp, lower_ast::lower_program_ast, passes::run_core_passes_with_interner},
    lir::{
        BlockId, LirBlock, LirConst, LirFuncId, LirFunction, LirInstr, LirProgram, LirTerminator,
        LirVar, emit_llvm::emit_llvm_ir, lower::lower_aether_program_with_interner,
    },
    llvm::{LlvmModule, emit_prelude_and_arith, pipeline::compile_ir_to_object, render_module},
    syntax::{expression::ExprId, interner::Interner, lexer::Lexer, parser::Parser},
    types::infer_type::InferType,
};

fn parse_and_lower_core(src: &str) -> (flux::core::CoreProgram, Interner) {
    let mut parser = Parser::new(Lexer::new(src));
    let program = parser.parse_program();
    assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
    let interner = parser.take_interner();
    let mut compiler = Compiler::new_with_interner("<test>", interner.clone());
    let hm_expr_types: HashMap<ExprId, InferType> = compiler.infer_expr_types_for_program(&program);
    let mut core = lower_program_ast(&program, &hm_expr_types);
    run_core_passes_with_interner(&mut core, &interner, false).expect("core passes should succeed");
    (core, interner)
}

/// Lowers `core` through Aether, which gives each binder its representation.
fn lower_to_lir(core: &flux::core::CoreProgram, interner: &Interner) -> LirProgram {
    let (aether, _) = lower_core_to_aether_program(core, Some(interner), Default::default())
        .expect("Aether lowering should succeed");
    lower_aether_program_with_interner(&aether, Some(interner), None)
}

fn compile_to_llvm_ir(src: &str) -> String {
    let (core, interner) = parse_and_lower_core(src);
    emit_llvm_ir(&lower_to_lir(&core, &interner))
}

fn llvm_function_text<'a>(ll: &'a str, name: &str) -> &'a str {
    let marker = format!("@{name}(");
    let start = ll.find(&marker).unwrap_or_else(|| panic!("missing function {name}"));
    let function_start = ll[..start].rfind("define ").unwrap_or(start);
    let rest = &ll[function_start..];
    let end = rest.find("\ndefine ").unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn optimization_level_changes_native_object_output() {
    let scratch = Scratch::new("profile-opt");
    let o0 = scratch.join("o0.o");
    let o2 = scratch.join("o2.o");
    let source = r#"
        define i32 @main() {
          %value = add i32 20, 22
          ret i32 %value
        }
    "#;
    compile_ir_to_object(source, &o0, 0).expect("-O0 native compilation should succeed");
    compile_ir_to_object(source, &o2, 2).expect("-O2 native compilation should succeed");
    assert_ne!(fs::read(&o0).unwrap(), fs::read(&o2).unwrap());
}

#[test]
fn lowers_single_function_with_entry() {
    let rendered = compile_to_llvm_ir(
        r#"
fn main(x) {
    let y = x
    y
}
"#,
    );

    // `main` is renamed to `flux_main` with ccc calling convention.
    assert!(rendered.contains("@flux_main"), "expected flux_main in output");
}

#[test]
fn lowers_factorial_with_control_flow_and_recursion() {
    let rendered = compile_to_llvm_ir(
        r#"
fn factorial(n, acc) {
    if n == 0 { acc } else { factorial(n - 1, n * acc) }
}
"#,
    );

    let factorial = llvm_function_text(&rendered, "flux_factorial");
    assert!(factorial.contains(" = sub i64 "), "expected subtraction:\n{factorial}");
    assert!(factorial.contains(" = mul i64 "), "expected multiplication:\n{factorial}");
    assert!(
        factorial.contains("tail call fastcc i64 @flux_factorial("),
        "expected a tail call to itself:\n{factorial}"
    );
}

#[test]
fn lowers_fibonacci_with_recursive_calls() {
    let rendered = compile_to_llvm_ir(
        r#"
fn fibonacci(n) {
    if n < 2 { n } else { fibonacci(n - 1) + fibonacci(n - 2) }
}
"#,
    );

    let fibonacci = llvm_function_text(&rendered, "flux_fibonacci");
    // The second is an `invoke`, which releases the first's result on a panic.
    let calls =
        ["call", "invoke"].map(|instruction| format!("{instruction} fastcc i64 @flux_fibonacci("));
    assert_eq!(
        calls.iter().map(|call| fibonacci.matches(call).count()).sum::<usize>(),
        2,
        "expected two calls to itself:\n{fibonacci}"
    );
    assert!(fibonacci.contains(" = add i64 %"), "expected addition:\n{fibonacci}");
}

#[test]
fn lowers_lambda_in_expression_via_closure_dispatch() {
    let rendered = compile_to_llvm_ir(
        r#"
fn main(x) {
    let f = fn (y) { y }
    f(x)
}
"#,
    );
    assert!(rendered.contains("flux_make_closure"), "expected closure creation");
    assert!(rendered.contains("flux_call_closure"), "expected closure call");
}

#[test]
fn lowers_float_math_primops_to_calls_on_raw_floats() {
    let rendered = compile_to_llvm_ir(
        r#"
fn main(x) {
    round(ceil(floor(log(exp(cos(sin(sqrt(x))))))))
}
"#,
    );

    // LLVM's own function where it has one, and the C library's otherwise.
    let functions = [
        "llvm.sqrt.f64",
        "sin",
        "cos",
        "exp",
        "log",
        "llvm.floor.f64",
        "llvm.ceil.f64",
        "llvm.round.f64",
    ];
    for function in functions {
        let call = format!("call ccc double @{function}(");
        assert!(rendered.contains(&call), "expected `{call}`:\n{rendered}");
    }
}

#[test]
fn lowers_bitwise_primops_to_integer_llvm_ops() {
    let rendered = compile_to_llvm_ir(
        r#"
fn main(x, y) {
    bit_and(x, y) + bit_or(x, y) + bit_xor(x, y) + bit_shl(x, y) + bit_shr(x, y)
}
"#,
    );

    assert!(rendered.contains(" and i64 "), "expected integer and");
    assert!(rendered.contains(" or i64 "), "expected integer or");
    assert!(rendered.contains(" xor i64 "), "expected integer xor");
    assert!(rendered.contains(" shl i64 "), "expected integer shl");
    assert!(rendered.contains(" ashr i64 "), "expected integer ashr");

    // LLVM makes a shift by 64 or more, or by a negative amount, poison. The
    // VM takes the amount modulo 64, so native code must mask it first (KI-218).
    let masked: std::collections::HashSet<&str> = rendered
        .lines()
        .filter_map(|line| {
            let (dst, rhs) = line.trim().split_once(" = and i64 ")?;
            rhs.ends_with(", 63").then_some(dst)
        })
        .collect();
    let variable_shifts: Vec<&str> = rendered
        .lines()
        .map(str::trim)
        .filter(|line| line.contains(" = shl i64 ") || line.contains(" = ashr i64 "))
        .filter(|line| line.rsplit(", ").next().is_some_and(|amount| amount.starts_with('%')))
        .collect();
    assert!(!variable_shifts.is_empty(), "expected shifts by a run-time amount");
    for shift in variable_shifts {
        let amount = shift.rsplit(", ").next().unwrap_or_default();
        assert!(masked.contains(amount), "shift amount is not masked to 6 bits: {shift}");
    }
}

/// Int division and remainder run inline: the zero check panics out of
/// line, and the common path makes no call into the C runtime.
#[test]
fn int_division_runs_without_a_runtime_call() {
    let ll = compile_to_llvm_ir(
        r#"
fn quot(x: Int, y: Int) -> Int { x / y }
fn rem(x: Int, y: Int) -> Int { x % y }
"#,
    );
    for name in ["flux_quot", "flux_rem"] {
        let text = llvm_function_text(&ll, name);
        assert!(
            !text.contains("flux_rt_div_loc") && !text.contains("flux_rt_mod_loc"),
            "{name} calls the C runtime:\n{text}"
        );
    }
}

/// The text of the function `@name` defines, found by its `define` line
/// rather than its first mention, which may be a call.
fn defined_function<'a>(ll: &'a str, name: &str) -> &'a str {
    let marker = format!("@{name}(");
    let start = ll
        .match_indices("define ")
        .map(|(at, _)| at)
        .find(|&at| ll[at..].lines().next().is_some_and(|line| line.contains(&marker)))
        .unwrap_or_else(|| panic!("no definition of {name}:\n{ll}"));
    let rest = &ll[start..];
    &rest[..rest.find("\n}").map_or(rest.len(), |end| end + 2)]
}

/// An Int function's known calls go to a worker over raw words, and its own
/// symbol stays a tagged wrapper (proposal 0209). Before, every recursive
/// call tagged its argument and untagged its result, which also hid fib's
/// associative add from LLVM's tail-recursion elimination.
// @KI-256: part b, raw Int workers for direct calls.
#[test]
fn an_int_function_calls_its_raw_worker() {
    let ran = crate::support::flux_runner::flux_source(
        r#"
fn fibonacci(n: Int) -> Int {
    if n < 2 { n } else { fibonacci(n - 1) + fibonacci(n - 2) }
}

fn main() with IO {
    print(fibonacci(20))
}
"#,
        "raw_int_worker",
    )
    .native()
    .no_cache()
    .args(&["--emit-llvm"])
    .run();
    assert!(ran.success, "--emit-llvm failed:\n{}", ran.stderr);
    let ll = &ran.stdout;
    let worker = defined_function(ll, "flux_fibonacci$w");
    assert!(
        worker.starts_with("define internal fastcc i64 @flux_fibonacci$w(i64"),
        "the worker isn't internal over a raw word:\n{worker}"
    );
    let recursive = worker.matches("call fastcc i64 @flux_fibonacci$w(i64").count();
    assert_eq!(recursive, 2, "the worker's recursive calls don't name it:\n{worker}");
    assert!(!worker.contains("@flux_fibonacci("), "the worker calls the tagged wrapper:\n{worker}");
    let wrapper = defined_function(ll, "flux_fibonacci");
    let count = |op: &str| wrapper.lines().filter(|line| line.contains(op)).count();
    assert_eq!(count("@flux_unbox_int_move("), 1, "the wrapper doesn't unbox once:\n{wrapper}");
    assert_eq!(count("@flux_fibonacci$w("), 1, "the wrapper doesn't call the worker:\n{wrapper}");
    assert_eq!(count("@flux_box_int("), 1, "the wrapper doesn't box once:\n{wrapper}");
}

// @KI-259: a callee that yields returns the sentinel (10), so the caller tests
// the call's result and does not call `flux_is_yielding`. @KI-258: a final
// yield returns 26, one bit away: one test takes either, and the yield block
// tells them apart by the result too.
#[test]
fn a_call_that_may_yield_compares_its_result_with_the_sentinel() {
    let ran = crate::support::flux_runner::flux_source(
        r#"
effect Abort {
    done : (Int) -> Int
}

fn product(xs: List<Int>) -> Int with Abort {
    match xs {
        [] -> 0,
        [y | ys] -> if y == 0 { perform Abort.done(0) } else { y * product(ys) },
    }
}

fn main() with IO {
    print(product([3, 2, 1, 0, 5]) handle Abort { done(resume, r) -> r })
}
"#,
        "yield_check_sentinel",
    )
    .native()
    .no_cache()
    .args(&["--emit-llvm"])
    .run();
    assert!(ran.success, "--emit-llvm failed:\n{}", ran.stderr);
    let product = llvm_function_text(&ran.stdout, "flux_product");
    let lines: Vec<&str> = product.lines().map(str::trim).collect();
    let call = lines
        .iter()
        .position(|line| line.contains("call fastcc i64 @flux_product("))
        .unwrap_or_else(|| panic!("no recursive call in product:\n{product}"));
    let result = lines[call].split(" = ").next().expect("the call has a result");
    let merge = format!("or i64 {result}, 16");
    let merged = lines[call + 1..]
        .iter()
        .take(3)
        .find(|line| line.contains(&merge))
        .and_then(|line| line.split(" = ").next())
        .unwrap_or_else(|| panic!("the recursive call's result is not merged:\n{product}"));
    let compare = format!("icmp eq i64 {merged}, 26");
    assert!(
        lines[call + 1..].iter().take(4).any(|line| line.contains(&compare)),
        "the recursive call's result is not compared with the sentinels:\n{product}"
    );
    let is_final = format!("icmp eq i64 {result}, 26");
    assert!(
        lines.iter().any(|line| line.contains(&is_final)),
        "the yield block doesn't test for a final yield:\n{product}"
    );
    assert!(
        !product.contains("@flux_is_yielding"),
        "product still calls flux_is_yielding:\n{product}"
    );
}

#[test]
fn emitted_factorial_module_verifies_with_opt_when_available() {
    if Command::new("opt").arg("--version").output().is_err() {
        return;
    }

    let ll = compile_to_llvm_ir(
        r#"
fn factorial(n, acc) {
    if n == 0 { acc } else { factorial(n - 1, n * acc) }
}
"#,
    );
    let scratch = Scratch::new("llvm_codegen");
    let path = scratch.join("module.ll");
    fs::write(&path, &ll).expect("write ll");
    let output = Command::new("opt")
        .arg("--disable-output")
        .arg("-passes=verify")
        .arg(&path)
        .output()
        .expect("run opt");
    let _ = fs::remove_file(&path);
    assert!(
        output.status.success(),
        "opt verify failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// An Int is boxed and unboxed by helpers that take either form, and an
/// unbox that is given its word releases it. A word that was boxed here is
/// known to hold an Int, so its release is the cheaper one (KI-039).
#[test]
fn boxing_instructions_call_the_int_box_helpers() {
    let mut program = LirProgram::new();
    program.push_function(LirFunction {
        name: "rebox".to_string(),
        id: LirFuncId(1),
        qualified_name: "rebox".to_string(),
        is_dict_def: false,
        params: vec![LirVar(0)],
        blocks: vec![LirBlock {
            id: BlockId(0),
            params: Vec::new(),
            instrs: vec![
                LirInstr::UnboxInt { dst: LirVar(1), val: LirVar(0), release: true },
                LirInstr::BoxInt { dst: LirVar(2), raw: LirVar(1) },
                LirInstr::Copy { dst: LirVar(3), src: LirVar(0) },
                LirInstr::Drop { val: LirVar(2) },
                LirInstr::Drop { val: LirVar(3) },
            ],
            terminator: LirTerminator::Return(LirVar(1)),
            locs: Vec::new(),
            term_loc: Default::default(),
        }],
        next_var: 4,
        capture_vars: Vec::new(),
        raw_words: std::collections::HashMap::new(),
        raw_result: None,
        is_worker: false,
        debug: None,
    });
    let ll = emit_llvm_ir(&program);
    let rebox = llvm_function_text(&ll, "flux_rebox");
    let unbox = "%v1 = call fastcc i64 @flux_unbox_int_move(i64 %v0)";
    assert!(rebox.contains(unbox), "{rebox}");
    assert!(rebox.contains("%v2 = call fastcc i64 @flux_box_int(i64 %v1)"), "{rebox}");
    assert!(rebox.contains("call fastcc void @flux_drop_int(i64 %v2)"), "{rebox}");
    assert!(rebox.contains("call fastcc void @flux_drop_inline(i64 %v3)"), "{rebox}");
}

/// `LirConst::Int` is a raw word, emitted as the number itself. A
/// `BigInt` literal is a static box, which making and releasing cost
/// nothing (KI-039).
#[test]
fn an_int_constant_is_raw_and_a_big_int_is_a_static_box() {
    let big = 1i64 << 62;
    let mut program = LirProgram::new();
    program.push_function(LirFunction {
        name: "consts".to_string(),
        id: LirFuncId(1),
        qualified_name: "consts".to_string(),
        is_dict_def: false,
        params: Vec::new(),
        blocks: vec![LirBlock {
            id: BlockId(0),
            params: Vec::new(),
            instrs: vec![
                LirInstr::Const { dst: LirVar(0), value: LirConst::Int(5) },
                LirInstr::Const { dst: LirVar(1), value: LirConst::BigInt(big) },
            ],
            terminator: LirTerminator::Return(LirVar(1)),
            locs: Vec::new(),
            term_loc: Default::default(),
        }],
        next_var: 2,
        capture_vars: Vec::new(),
        raw_words: std::collections::HashMap::new(),
        raw_result: None,
        is_worker: false,
        debug: None,
    });
    let ll = emit_llvm_ir(&program);
    let consts = llvm_function_text(&ll, "flux_consts");
    assert!(consts.contains("add i64 5, 0"), "{consts}");
    assert!(consts.contains("@flux.int.0"), "{consts}");
    let object = ll.lines().find(|line| line.starts_with("@flux.int.0 =")).expect("the box");
    assert!(object.contains("constant") && object.contains("i8 246"), "{object}");
    assert!(object.contains(&format!("i64 {big}")), "{object}");
}

/// A walk that takes each cell apart (KI-164's `nodes`, binarytrees'
/// `check_tree` clone) frees one on every node. On macOS arm64 the common
/// case, a chunk block on the thread that owns the heap, goes back on its
/// class's list in place: the owner is recognised by TPIDRRO_EL0 and its heap
/// read from a plain global, since reaching the thread-local heap there is a
/// thunk call. TPIDR_EL0 holds the CPU number on Darwin, so it can't name the
/// owner. Elsewhere the runtime frees it.
#[test]
fn a_shell_free_pushes_an_owned_chunk_block_inline() {
    let mut program = LirProgram::new();
    program.push_function(LirFunction {
        name: "walk".to_string(),
        id: LirFuncId(1),
        qualified_name: "walk".to_string(),
        is_dict_def: false,
        params: vec![LirVar(0)],
        blocks: vec![LirBlock {
            id: BlockId(0),
            params: Vec::new(),
            instrs: vec![
                LirInstr::FreeShell { val: LirVar(0) },
                LirInstr::Const { dst: LirVar(1), value: LirConst::Tagged(0) },
            ],
            terminator: LirTerminator::Return(LirVar(1)),
            locs: Vec::new(),
            term_loc: Default::default(),
        }],
        next_var: 2,
        capture_vars: Vec::new(),
        raw_words: std::collections::HashMap::new(),
        raw_result: None,
        is_worker: false,
        debug: None,
    });

    let ll = emit_llvm_ir(&program);
    let walk = llvm_function_text(&ll, "flux_walk");
    let walk = &walk[..walk.find("\n}").expect("an unclosed function")];
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert!(walk.contains("call ccc void @flux_free_shell(i64"), "{walk}");
        assert!(!ll.contains("@flux_free_shell_inline("), "{ll}");
        return;
    }
    assert!(walk.contains("call fastcc void @flux_free_shell_inline(i64"), "{walk}");
    assert!(!walk.contains("@flux_free_shell("), "{walk}");

    let define = "define internal fastcc void @flux_free_shell_inline(i64 %val) alwaysinline";
    let start = ll.find(define).unwrap_or_else(|| panic!("no inline shell free:\n{ll}"));
    let helper = &ll[start..start + ll[start..].find("\n}").expect("an unclosed function")];
    // Only a chunk block freed by the heap's owner is pushed here; a malloc
    // block, a worker's free and the debug heap (which has no owner) all
    // take the runtime's path, which keeps the debug heap's count check.
    assert!(helper.contains("%from_chunk = icmp slt i8 %class_byte, 0"), "{helper}");
    assert!(
        helper.contains("%thread = call i64 asm \"mrs $0, TPIDRRO_EL0\", \"=r\"()"),
        "{helper}"
    );
    assert!(helper.contains("%owner = load i64, ptr @flux_heap_owner"), "{helper}");
    assert!(
        helper.contains("%heap_ptr = getelementptr i8, ptr @flux_heap_owner, i64 8"),
        "{helper}"
    );
    assert!(helper.contains("%heap = load ptr, ptr %heap_ptr"), "{helper}");
    assert!(helper.contains("store ptr %head, ptr %ptr"), "{helper}");
    assert!(helper.contains("store ptr %block, ptr %slot"), "{helper}");
    assert!(helper.contains("call ccc void @flux_free_shell(i64 %val)"), "{helper}");
    assert!(!helper.contains("threadlocal"), "{helper}");
    assert!(ll.contains("@flux_heap_owner = external global [2 x i64]"), "{ll}");
}

#[test]
fn outlines_excess_run_async_with_calls_before_llvm_rendering() {
    let mut instrs = vec![
        LirInstr::Const { dst: LirVar(0), value: LirConst::Tagged(1) },
        LirInstr::Const { dst: LirVar(1), value: LirConst::Tagged(0) },
        LirInstr::Const { dst: LirVar(2), value: LirConst::Tagged(0) },
        LirInstr::Const { dst: LirVar(3), value: LirConst::None },
    ];
    for idx in 0..9 {
        instrs.push(LirInstr::PrimCall {
            dst: Some(LirVar(4 + idx)),
            op: CorePrimOp::FiberRunAsyncWith,
            args: vec![LirVar(0), LirVar(1), LirVar(2), LirVar(3)],
        });
    }

    let mut program = LirProgram::new();
    program.push_function(LirFunction {
        name: "main".to_string(),
        id: LirFuncId(1),
        qualified_name: "main".to_string(),
        is_dict_def: false,
        params: Vec::new(),
        blocks: vec![LirBlock {
            id: BlockId(0),
            params: Vec::new(),
            instrs,
            terminator: LirTerminator::Return(LirVar(12)),
            locs: Vec::new(),
            term_loc: Default::default(),
        }],
        next_var: 13,
        capture_vars: Vec::new(),
        raw_words: std::collections::HashMap::new(),
        raw_result: None,
        is_worker: false,
        debug: None,
    });

    let ll = emit_llvm_ir(&program);
    let main = llvm_function_text(&ll, "flux_main");
    assert_eq!(
        main.matches("@flux_fiber_run_async_with").count(),
        8,
        "main should keep only the safe inline call-site count:\n{main}"
    );

    let helper_name = "flux___flux_run_async_with_outline_main_";
    let helper_line = ll[..]
        .lines()
        .find(|line| line.contains(helper_name) && line.starts_with("define internal fastcc"))
        .unwrap_or_else(|| panic!("missing noinline helper definition:\n{ll}"));
    assert!(helper_line.contains("noinline"));
    // A caught panic unwinds through Flux functions, which are `nounwind`
    // only where it does not: on Windows (KI-126).
    assert_eq!(helper_line.contains("nounwind"), cfg!(windows));

    let helper_symbol = helper_line
        .split('@')
        .nth(1)
        .and_then(|tail| tail.split('(').next())
        .expect("helper symbol in definition");
    let helper_marker = format!("define internal fastcc i64 @{helper_symbol}(");
    let helper_start = ll
        .find(&helper_marker)
        .unwrap_or_else(|| panic!("missing helper definition marker {helper_marker}"));
    let helper_rest = &ll[helper_start..];
    let helper_end = helper_rest.find("\ndefine ").unwrap_or(helper_rest.len());
    let helper = &helper_rest[..helper_end];
    assert_eq!(helper.matches("@flux_fiber_run_async_with").count(), 1);
}

/// @KI-394: LLVM deletes the landing pads of a call to anything `nounwind`, so
/// nothing a panic unwinds through may be declared so: not a runtime function
/// that panics or runs Flux code, and not the wrapper a closure is called by.
#[test]
fn what_a_panic_unwinds_through_is_not_nounwind_ki394() {
    let ll = compile_to_llvm_ir(
        r#"
effect Ask { ask : (Int) -> Int }

fn risky(n: Int) -> Int { if n > 0 { panic("boom") } else { parse_int("x") } }

fn asks(n: Int) -> Int with Ask { perform Ask.ask(n) }

fn apply(f: (Int) -> Int, n: Int) -> Int { f(n) }

fn main() -> Int {
    apply(risky, 1) + (asks(1) handle Ask { ask(resume, x) -> risky(resume(x)) })
}
"#,
    );
    let line = |start: &str, name: &str| {
        ll.lines()
            .find(|line| line.starts_with(start) && line.contains(name))
            .unwrap_or_else(|| panic!("no `{start}` of {name}:\n{ll}"))
    };
    for name in ["@flux_panic(", "@flux_parse_int(", "@flux_yield_prompt("] {
        let declare = line("declare ", name);
        assert_eq!(declare.contains("nounwind"), cfg!(windows), "{declare}");
    }
    let wrapper = line("define ", ".closure_entry(");
    assert_eq!(wrapper.contains("nounwind"), cfg!(windows), "{wrapper}");
    // What cannot panic stays `nounwind`, or every frame would pay for it.
    let dup = line("declare ", "@flux_dup(");
    assert!(dup.contains("nounwind"), "{dup}");
}

// ---------------------------------------------------------------------------
// Snapshot coverage (previously tests/llvm_codegen_snapshots.rs)
// ---------------------------------------------------------------------------

#[test]
fn emitted_prelude_and_arith_snapshot() {
    let mut module = LlvmModule {
        debug: None,
        source_filename: Some("helpers.flx".into()),
        target_triple: Some("x86_64-unknown-linux-gnu".into()),
        data_layout: Some("e-m:e-p:64:64-i64:64-n8:16:32:64-S128".into()),
        ..LlvmModule::new()
    };
    emit_prelude_and_arith(&mut module);
    emit_prelude_and_arith(&mut module);

    insta::with_settings!({
        snapshot_path => "../snapshots/llvm",
        prepend_module_to_snapshot => false,
    }, {
        insta::assert_snapshot!("emitted_prelude_and_arith", render_module(&module));
    });
}

#[test]
fn emitted_prelude_and_arith_opt_verify_if_available() {
    if Command::new("opt").arg("--version").output().is_err() {
        return;
    }

    let mut module = LlvmModule::new();
    emit_prelude_and_arith(&mut module);
    let ll = render_module(&module);
    let scratch = Scratch::new("llvm_phase2");
    let temp = scratch.join("module.ll");

    fs::write(&temp, ll).expect("write ll file");
    let output = Command::new("opt")
        .arg("--disable-output")
        .arg("-passes=verify")
        .arg(&temp)
        .output()
        .expect("run opt");
    let _ = fs::remove_file(&temp);

    assert!(
        output.status.success(),
        "opt verification failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Every program imports the prelude's modules, and `--emit-llvm` lowers them
/// all as one merged program, so it must not mistake one module's expressions
/// for another's (KI-053).
#[test]
fn emit_llvm_prints_ir_for_a_program_that_imports_the_prelude() {
    let ran = crate::support::flux_runner::flux_file("examples/guide/arithmetic.flx")
        .native()
        .args(&["--emit-llvm"])
        .run();
    assert!(ran.success, "--emit-llvm failed:\n{}", ran.stderr);
    assert!(ran.stdout.contains("define "), "no function in the emitted IR:\n{}", ran.stdout);
}

/// `name`'s LIR in `source`, as `flux --native --dump-lir` prints it.
fn lir_of(source: &str, label: &str, name: &str) -> String {
    let ran = crate::support::flux_runner::flux_source(source, label)
        .native()
        .no_cache()
        .args(&["--dump-lir"])
        .run();
    assert!(ran.success, "--dump-lir failed:\n{}", ran.stderr);
    let header = format!("fn {name} [");
    let lines: Vec<&str> = ran
        .stdout
        .lines()
        .skip_while(|line| !line.starts_with(&header))
        .take_while(|line| *line != "}")
        .collect();
    assert!(!lines.is_empty(), "no `{name}` in the LIR:\n{}", ran.stdout);
    lines.join("\n")
}

/// An Int let is a raw word natively: a chain of Int operations on lets
/// neither untags nor tags between them. The literal operand is a raw
/// constant, and in the raw worker the parameters arrive raw and the result
/// leaves raw; the wrapper unboxes and boxes them (KI-256).
#[test]
fn int_arithmetic_on_lets_has_no_tag_or_untag_between_operations() {
    let lir = lir_of(
        r#"
fn mix(x: Int, y: Int) -> Int {
    let a = x * 2
    let b = a + y
    b - 1
}

fn main() with IO {
    print(mix(3, 4))
}
"#,
        "raw_int_chain",
        "mix$w",
    );
    assert!(!lir.contains("tag_int("), "{lir}");
    assert_eq!(lir.matches("unbox_int_move(").count(), 0, "{lir}");
    assert_eq!(lir.matches("= box_int(").count(), 0, "{lir}");
    assert!(lir.contains("const Int(2)"), "{lir}");
}

/// A Float let is a raw double natively (proposal 0210): a chain of Float
/// operations neither boxes nor unboxes between them, and calls no runtime
/// helper. In the worker the parameters arrive raw and the result leaves
/// raw, so nothing is counted either.
#[test]
fn float_arithmetic_on_lets_has_no_box_or_unbox_between_operations() {
    let lir = lir_of(
        r#"
fn mix(x: Float, y: Float) -> Float {
    let a = x * 2.0
    let b = a + y
    b - 1.5
}

fn main() with IO {
    print(mix(3.0, 4.0))
}
"#,
        "raw_float_chain",
        "mix$w",
    );
    for absent in ["box_float(", "unbox_float", "call F", "drop ", "dup "] {
        assert!(!lir.contains(absent), "`{absent}` in:\n{lir}");
    }
    for op in ["fmul(", "fadd(", "fsub("] {
        assert_eq!(lir.matches(op).count(), 1, "`{op}` in:\n{lir}");
    }
}

/// A Float function's known calls go to a worker whose Float positions are
/// LLVM doubles (proposal 0210); its own symbol stays the boxing wrapper.
#[test]
fn a_float_function_calls_its_double_worker() {
    let ran = crate::support::flux_runner::flux_source(
        r#"
fn mix(x: Float, y: Float, n: Int) -> Float {
    if n == 0 { x } else { mix(x * 0.5 + y, y, n - 1) }
}

fn main() with IO {
    print(mix(3.0, 4.0, 10))
}
"#,
        "raw_float_worker",
    )
    .native()
    .no_cache()
    .args(&["--emit-llvm"])
    .run();
    assert!(ran.success, "--emit-llvm failed:\n{}", ran.stderr);
    let ll = &ran.stdout;
    let worker = defined_function(ll, "flux_mix$w");
    assert!(
        worker.starts_with("define internal fastcc double @flux_mix$w(double"),
        "the worker isn't internal over doubles:\n{worker}"
    );
    for absent in ["flux_box_float_rt", "flux_unbox_float_rt", "flux_bump_alloc"] {
        assert!(!worker.contains(absent), "the worker calls `{absent}`:\n{worker}");
    }
    let wrapper = defined_function(ll, "flux_mix");
    let calls = wrapper.lines().filter(|line| line.contains("@flux_mix$w(")).count();
    assert_eq!(calls, 1, "the wrapper doesn't call the worker:\n{wrapper}");
}

const RAW_FIELDS: &str = r#"
data Vec { Vec(Float, Float, Float) }

fn scale(v: Vec, k: Float) -> Vec {
    match v { Vec(x, y, z) -> Vec(x * k, y * k, z * k) }
}

fn norm2(v: Vec) -> Float {
    match v { Vec(x, y, z) -> x * x + y * y + z * z }
}

fn main() with IO {
    print(norm2(scale(Vec(1.0, 2.0, 3.0), 2.0)))
}
"#;

/// A constructor's trailing Float fields are raw words in its cell
/// (proposal 0210, S2): a match reads them raw and a constructor takes them
/// raw, so no field is boxed, unboxed or counted on the way.
#[test]
fn a_constructor_s_float_fields_are_read_and_written_raw() {
    let scale = lir_of(RAW_FIELDS, "raw_fields", "scale$w");
    for absent in ["box_float(", "unbox_float", "dup "] {
        assert!(!scale.contains(absent), "`{absent}` in:\n{scale}");
    }
    let norm2 = lir_of(RAW_FIELDS, "raw_fields", "norm2$w");
    assert!(!norm2.contains("unbox_float"), "{norm2}");
}

/// A cell whose fields are all raw Floats has nothing for the runtime to
/// scan, and its count word gives the raw count in its high half: three of
/// three is `3 | 3 << 16`. A constant one is static, with the doubles' bits
/// in place of references to Float boxes.
#[test]
fn a_cell_of_raw_floats_scans_nothing_and_counts_its_raw_fields() {
    let ran = crate::support::flux_runner::flux_source(RAW_FIELDS, "raw_fields_ir")
        .native()
        .no_cache()
        .args(&["--emit-llvm"])
        .run();
    assert!(ran.success, "--emit-llvm failed:\n{}", ran.stderr);
    let ll = &ran.stdout;
    let worker = defined_function(ll, "flux_scale$w");
    assert!(
        worker.contains("@flux_bump_alloc_filled(i32 32, i32 0, i32 242)"),
        "the fresh cell isn't allocated with scan 0:\n{worker}"
    );
    assert!(worker.contains("store i32 196611,"), "no raw count in the count word:\n{worker}");
    let statics: Vec<&str> = ll.lines().filter(|line| line.starts_with("@flux.ctor.")).collect();
    assert!(
        statics.iter().any(|line| line.contains("i8 0, i8 242, i16 0, i32 ")
            && line.contains(", i32 196611,")
            && !line.contains("@flux.float")),
        "no static Vec with raw fields:\n{}",
        statics.join("\n")
    );
}

/// Both arms of an Int let's `if` give a raw word: the literal arm is a raw
/// constant, and nothing is tagged on the way into the join.
#[test]
fn an_int_join_takes_raw_words_from_both_arms() {
    let lir = lir_of(
        r#"
fn pick(n: Int, flag: Bool) -> Int {
    let r: Int = if flag { 7 } else { n + 1 }
    r * 2
}

fn main() with IO {
    print(pick(5, false))
}
"#,
        "raw_int_join",
        "pick$w",
    );
    assert!(!lir.contains("tag_int("), "{lir}");
    assert!(lir.contains("const Int(7)"), "{lir}");
}

/// A match of a raw Int against literals compares words, with no call into
/// the runtime.
#[test]
fn an_int_literal_match_compares_raw_words() {
    let lir = lir_of(
        r#"
fn named(n: Int) -> String {
    match n % 4 {
        0 -> "zero",
        1 -> "one",
        _ -> "many",
    }
}

fn main() with IO {
    print(named(9))
}
"#,
        "raw_int_match",
        "named$w",
    );
    assert!(!lir.contains("call CmpEq("), "{lir}");
    assert_eq!(lir.matches("icmp eq").count(), 2, "{lir}");
}

/// A call to a function that may yield, whose result is only returned, is
/// a tail call, so a loop that performs once per turn leaves no frame
/// behind each turn for the next perform to yield through (KI-232). A call
/// whose result is worked on stays a call.
#[test]
fn an_effectful_call_whose_result_is_returned_is_a_tail_call_ki232() {
    let source = r#"
effect Tick {
    tick : (Int) -> ()
}

fn countdown(i: Int) -> Int with Tick {
    if i == 0 { i } else {
        perform Tick.tick(i)
        countdown(i - 1)
    }
}

fn summed(i: Int) -> Int with Tick {
    if i == 0 { i } else {
        perform Tick.tick(i)
        summed(i - 1) + 1
    }
}

fn main() with IO {
    print(countdown(3) handle Tick { tick(resume, x) -> resume(()) })
    print(summed(3) handle Tick { tick(resume, x) -> resume(()) })
}
"#;
    let direct_call =
        |lir: &str| lir.lines().any(|l| l.contains("= call ") && l.contains("[direct "));
    let tail = lir_of(source, "effectful_tail_call_ki232", "countdown");
    assert!(tail.contains("tailcall "), "{tail}");
    assert!(!direct_call(&tail), "{tail}");
    let not_tail = lir_of(source, "effectful_tail_call_ki232", "summed");
    assert!(!not_tail.contains("tailcall "), "{not_tail}");
    assert!(direct_call(&not_tail), "{not_tail}");
}

/// A clause that resumes as its last act, written in a function whose
/// effects may suspend, gives `resume` no continuation of its own: one that
/// only returned the result was extended once per perform, so a loop of
/// performs under another handler took time growing with the square of its
/// turns (KI-241). A clause that works on `resume`'s result keeps one.
#[test]
fn a_clause_that_resumes_as_its_last_act_extends_nothing_ki241() {
    let source = r#"
effect Read {
    read : () -> Int
}

effect Stop {
    stop : () -> Int
}

fn go(i: Int) -> Int with Read {
    let c = perform Read.read()
    if i == 0 { c } else { go(i - 1) }
}

fn last(n: Int) -> Int with Stop {
    go(n) handle Read { read(resume) -> resume(1) }
}

fn worked(n: Int) -> Int with Stop {
    go(n) handle Read { read(resume) -> resume(1) + 1 }
}

fn main() with IO {
    print(last(3) handle Stop { stop(resume) -> 0 })
    print(worked(3) handle Stop { stop(resume) -> 0 })
}
"#;
    let ran = crate::support::flux_runner::flux_source(source, "clause_extends_nothing_ki241")
        .native()
        .no_cache()
        .args(&["--emit-llvm"])
        .run();
    assert!(ran.success, "--emit-llvm failed:\n{}", ran.stderr);
    let clause = |owner: &str| -> String {
        let marker = format!("_{owner}_handler_");
        let start = ran
            .stdout
            .lines()
            .position(|l| {
                l.starts_with("define ") && l.contains(&marker) && !l.contains(".closure_entry")
            })
            .unwrap_or_else(|| panic!("no clause of `{owner}` in the IR:\n{}", ran.stdout));
        ran.stdout.lines().skip(start).take_while(|l| *l != "}").collect::<Vec<_>>().join("\n")
    };
    let last = clause("last");
    assert!(!last.contains("@flux_yield_extend"), "{last}");
    let worked = clause("worked");
    assert!(worked.contains("@flux_yield_extend"), "{worked}");
}

/// A reuse on the unique path of a function that can't yield writes in
/// place without testing the cell again. In one that can yield it tests
/// again: a continuation resumed twice shares the cell (KI-257).
#[test]
fn a_reuse_on_a_unique_path_tests_again_only_where_a_yield_can_share_the_cell() {
    let source = r#"
effect Tick {
    tick : () -> Int
}

fn next() -> Int with Tick {
    perform Tick.tick()
}

fn bump(xs: List<Int>) -> List<Int> {
    match xs {
        [h | t] -> [h + 1 | bump(t)],
        _ -> [],
    }
}

fn bump_ticking(xs: List<Int>) -> List<Int> with Tick {
    match xs {
        [h | t] -> [h + next() | bump_ticking(t)],
        _ -> [],
    }
}

fn main() with IO {
    let ys = bump_ticking(bump([1, 2, 3])) handle Tick {
        tick(resume) -> resume(1)
    }
    print(ys)
}
"#;
    let returning = lir_of(source, "reuse_in_place", "bump");
    assert_eq!(returning.matches("is_unique(").count(), 1, "{returning}");
    let yielding = lir_of(source, "reuse_tested_again", "bump_ticking");
    assert_eq!(yielding.matches("is_unique(").count(), 2, "{yielding}");
}

/// How many lines of LLVM code the continuations of `n` performs in a row take.
fn continuation_lines(n: usize) -> usize {
    let performs: String =
        (1..=n).map(|i| format!("    let a{i} = perform Ask.ask(a{})\n", i - 1)).collect();
    let source = format!(
        "effect Ask {{\n    ask : (Int) -> Int\n}}\n\nfn chain(a0: Int) -> Int with Ask {{\n\
         {performs}    a{n} + a0\n}}\n\nfn main() with IO {{\n    \
         print(chain(1) handle Ask {{ ask(resume, v) -> resume(v + 1) + 1 }})\n}}\n"
    );
    let ran = crate::support::flux_runner::flux_source(&source, "continuation_lines")
        .native()
        .no_cache()
        .args(&["--emit-llvm"])
        .run();
    assert!(ran.success, "--emit-llvm failed:\n{}", ran.stderr);
    ran.stdout
        .split("\ndefine ")
        .filter(|function| function.lines().next().is_some_and(|line| line.contains("chain$cont$")))
        .map(|function| function.lines().count())
        .sum()
}

/// The code after a perform is written once, however many performs come before
/// it. Four times the performs took over ten times the code when each
/// continuation held a copy of everything after its perform.
#[test]
fn the_code_of_a_chain_of_performs_grows_with_its_length() {
    let (short, long) = (continuation_lines(10), continuation_lines(40));
    assert!(short > 0, "no continuation was found");
    assert!(long < 5 * short, "10 performs take {short} lines, and 40 take {long}");
}
