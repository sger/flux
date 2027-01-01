//! The types the VM backend takes from the CFG: which variables hold an Int,
//! a Float or a Bool, and the contract of a function nobody annotated.

use crate::{
    cfg::{IrFunction, IrFunctionOrigin, IrInstr, IrProgram, IrType},
    compiler::Compiler,
    core::passes::lint::LintFlags,
    diagnostics::render_diagnostics,
    runtime::{runtime_type::RuntimeType, value::Value},
    syntax::{lexer::Lexer, parser::Parser, program::Program},
};

fn compiled(source: &str) -> (Compiler, Program) {
    let mut parser = Parser::new(Lexer::new(source));
    let program = parser.parse_program();
    assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
    let mut compiler = Compiler::new_with_interner("<test>", parser.take_interner());
    compiler
        .compile(&program)
        .unwrap_or_else(|diags| panic!("{}", render_diagnostics(&diags, Some(source), None)));
    (compiler, program)
}

fn cfg(source: &str) -> IrProgram {
    let (mut compiler, program) = compiled(source);
    compiler
        .phase_ir_lowering(&program, LintFlags::LOWERED)
        .unwrap_or_else(|diags| panic!("{}", render_diagnostics(&diags, Some(source), None)))
}

/// The types of the parameters a caller passes.
fn param_types(function: &IrFunction) -> Vec<&IrType> {
    function.explicit_params().iter().map(|param| &param.ty).collect()
}

fn closures(program: &IrProgram) -> Vec<&IrFunction> {
    program
        .functions()
        .iter()
        .filter(|function| matches!(function.origin, IrFunctionOrigin::FunctionLiteral))
        .collect()
}

/// Boxing makes a closure's parameters uniform words, so only their types say
/// that they hold scalars.
#[test]
fn a_closure_s_scalar_parameters_are_known() {
    let program = cfg(r#"
fn apply(f: (Int, Float) -> Bool) -> Bool { f(1, 2.0) }
fn main() { apply(\(n, x) -> n > 0 && x > 1.0) }
"#);
    let closures = closures(&program);
    assert_eq!(closures.len(), 1);
    assert_eq!(param_types(closures[0]), [&IrType::Int, &IrType::Float]);
}

/// The first parameter of a handler clause is `resume`.
#[test]
fn a_handler_clause_s_scalar_parameters_are_known() {
    let program = cfg(r#"
effect Ask { ask: (Int, Float) -> Int }
fn asks() -> Int with Ask { perform Ask.ask(1, 2.0) }
fn main() {
    asks() handle Ask { ask(resume, n, x) -> if x > 1.0 { resume(n + 1) } else { resume(n) } }
}
"#);
    let arms: Vec<_> = program
        .functions()
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.instrs)
        .filter_map(|instr| match instr {
            IrInstr::HandleScope { arms, .. } => Some(arms),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(arms.len(), 1);
    let clause = program.function(arms[0].function_id).expect("the clause is a function");
    assert_eq!(param_types(clause)[1..], [&IrType::Int, &IrType::Float]);
}

#[test]
fn a_match_that_gives_an_int_is_known_to() {
    let program = cfg(r#"
fn size(xs: List<Int>) -> Int {
    let n = match xs { [] -> 0, [h | _] -> h }
    n + 1
}
fn main() { size([1, 2]) }
"#);
    let results: Vec<_> = program
        .functions()
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.params)
        .map(|param| &param.ty)
        .collect();
    assert_eq!(results, [&IrType::Int]);
}

/// A top-level function's contract comes from the CFG when it has no
/// annotations, and needs its whole type, not only how its values are held.
#[test]
fn a_function_without_annotations_has_a_contract() {
    let source = r#"
fn pair(a, b) { [a + 1, b + 1] }
fn main() { pair(1, 2) }
"#;
    let (compiler, _) = compiled(source);
    let constants = &compiler.bytecode().constants;
    let contract = constants
        .iter()
        .find_map(|value| match value {
            Value::Function(function)
                if function.debug_info.as_ref()?.name.as_deref() == Some("pair") =>
            {
                function.contract.clone()
            }
            _ => None,
        })
        .expect("`pair` has a contract");
    assert_eq!(contract.params, [Some(RuntimeType::Int), Some(RuntimeType::Int)]);
    assert_eq!(contract.ret, Some(RuntimeType::List(Box::new(RuntimeType::Int))));
}
