//! The VM moves a local out of its slot at its last read (KI-261), so a
//! value handed on, such as an array to `Array.update`, keeps a count of
//! one.

use flux::bytecode::op_code::disassemble;
use flux::compiler::Compiler;
use flux::diagnostics::render_diagnostics;
use flux::runtime::value::Value;
use flux::syntax::lexer::Lexer;
use flux::syntax::parser::Parser;
use flux::vm::VM;

fn compiler_for(path: &str, input: &str) -> Compiler {
    let lexer = Lexer::new(input);
    let mut parser = Parser::new(lexer);
    let program = parser.parse_program();
    assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
    let interner = parser.take_interner();
    let mut compiler = Compiler::new_with_interner(path, interner);
    compiler
        .compile(&program)
        .unwrap_or_else(|diags| panic!("{}", render_diagnostics(&diags, Some(input), None)));
    compiler
}

fn run(input: &str) -> Value {
    let compiler = compiler_for("<unknown>", input);
    let mut vm = VM::new(compiler.bytecode());
    vm.run().unwrap();
    vm.last_popped_stack_elem().clone()
}

/// The disassembly of the function named `name`.
fn asm_of(input: &str, name: &str) -> String {
    asm_in("<unknown>", input, name)
}

fn asm_in(path: &str, input: &str, name: &str) -> String {
    let bytecode = compiler_for(path, input).bytecode();
    let function = bytecode
        .constants
        .iter()
        .find_map(|value| match value {
            Value::Function(f)
                if f.debug_info.as_ref().and_then(|info| info.name.as_deref()) == Some(name) =>
            {
                Some(f.clone())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no function `{name}`"));
    disassemble(&function.instructions)
}

const HELPERS: &str = r#"
fn size(xs) { len(xs) }
fn grow(xs, n) { [n | xs] }
"#;

/// An intrinsic's wrapper hands its parameters on without a copy.
#[test]
fn an_intrinsic_wrapper_moves_its_parameters_ki261() {
    let input = r#"
module Flow.Probe {
    public intrinsic fn update<a>(arr: Array<a>, index: Int, value: a) -> Array<a> = primop ArraySet
}
"#;
    // Only a file of the standard library may declare an intrinsic (E034).
    let asm = asm_in("lib/Flow/Probe.flx", input, "Flow.Probe.update");
    assert!(asm.contains("OpConsumeLocal0"), "the array is copied:\n{asm}");
    assert!(!asm.contains("OpGetLocal"), "a parameter is copied:\n{asm}");
}

/// A local read twice in a branch moves at the second read, on the AST
/// path that a function with an `if` takes.
#[test]
fn a_local_moves_at_its_last_read_in_a_branch_ki261() {
    let input = format!(
        r#"{HELPERS}
fn step(xs, n) {{
    if n > 0 {{
        let m = size(xs);
        let ys = grow(xs, m);
        size(ys)
    }} else {{
        0
    }}
}}
step([1, 2, 3], 1);
"#
    );
    assert_eq!(run(&input), Value::Integer(4));
    let asm = asm_of(&input, "step");
    assert!(asm.contains("OpConsumeLocal0"), "`xs` is copied at its last read:\n{asm}");
}

/// The same in a function with no branch, which takes the CFG path.
#[test]
fn a_local_moves_at_its_last_read_in_straight_line_code_ki261() {
    let input = format!(
        r#"{HELPERS}
fn step(xs) {{
    let m = size(xs);
    let ys = grow(xs, m);
    size(ys)
}}
step([1, 2, 3]);
"#
    );
    assert_eq!(run(&input), Value::Integer(4));
    let asm = asm_of(&input, "step");
    assert!(asm.contains("OpConsumeLocal"), "`xs` is copied at its last read:\n{asm}");
}

/// A later argument that reads the local keeps an earlier one from moving.
#[test]
fn a_local_read_by_a_later_argument_is_copied_first_ki261() {
    let input = format!(
        r#"{HELPERS}
fn step(xs, n) {{
    if n > 0 {{
        let ys = grow(xs, size(xs));
        size(ys) + size(xs)
    }} else {{
        0
    }}
}}
step([1, 2, 3], 1);
"#
    );
    assert_eq!(run(&input), Value::Integer(7));
}

/// A local still read after an `if` moves in neither arm; one read in a
/// single arm and nowhere after moves there.
#[test]
fn a_local_read_after_an_if_moves_in_neither_arm_ki261() {
    let live_after = format!(
        r#"{HELPERS}
fn pick(xs, n) {{
    let ys = if n > 0 {{ grow(xs, 1) }} else {{ grow(xs, 2) }};
    size(xs) + size(ys)
}}
pick([1, 2, 3], 1) + pick([1], 0);
"#
    );
    assert_eq!(run(&live_after), Value::Integer(10));
    let one_arm = format!(
        r#"{HELPERS}
fn pick(xs, n) {{
    let k = size(xs);
    let ys = if n > 0 {{ grow(xs, k) }} else {{ [k] }};
    size(ys)
}}
pick([1, 2, 3], 1) + pick([1], 0);
"#
    );
    assert_eq!(run(&one_arm), Value::Integer(5));
    let asm = asm_of(&one_arm, "pick");
    assert!(asm.contains("OpConsumeLocal0"), "`xs` is copied at its last read:\n{asm}");
}

/// A local a closure captures is never moved.
#[test]
fn a_captured_local_is_copied_ki261() {
    let input = format!(
        r#"{HELPERS}
fn step(xs, n) {{
    let f = fn() {{ size(xs) }};
    if n > 0 {{
        let ys = grow(xs, n);
        size(ys) + f()
    }} else {{
        f()
    }}
}}
step([1, 2, 3], 1);
"#
    );
    assert_eq!(run(&input), Value::Integer(7));
}

/// A `match` arm that binds the name again reads its own value, after the
/// outer local's last read.
#[test]
fn a_shadowed_local_reads_its_new_value_ki261() {
    let input = format!(
        r#"{HELPERS}
fn step(xs, n) {{
    let a = size(xs);
    match grow(xs, a) {{
        [h | xs] -> size(xs) + h + n,
        _ -> 0
    }}
}}
step([1, 2, 3], 1);
"#
    );
    assert_eq!(run(&input), Value::Integer(7));
}
