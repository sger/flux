//! Proposal 0212 on the VM: with `-O`, the copies Core makes of a function for
//! a known lambda, function or dictionary are compiled to bytecode, and their
//! callers call them.

use std::sync::Arc;

use crate::{
    bytecode::op_code::disassemble,
    compiler::Compiler,
    diagnostics::render_diagnostics,
    runtime::{compiled_function::CompiledFunction, value::Value},
    syntax::{lexer::Lexer, parser::Parser},
};

fn compiled(source: &str, optimize: bool) -> Compiler {
    let mut parser = Parser::new(Lexer::new(source));
    let program = parser.parse_program();
    assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
    let mut compiler = Compiler::new_with_interner("<test>", parser.take_interner());
    compiler
        .compile_with_opts(&program, optimize, false)
        .unwrap_or_else(|diags| panic!("{}", render_diagnostics(&diags, Some(source), None)));
    compiler
}

fn function(compiler: &Compiler, name: &str) -> Option<Arc<CompiledFunction>> {
    compiler.bytecode().constants.iter().find_map(|value| match value {
        Value::Function(function)
            if function.debug_info.as_ref().and_then(|debug| debug.name.as_deref())
                == Some(name) =>
        {
            Some(function.clone())
        }
        _ => None,
    })
}

fn asm(compiler: &Compiler, name: &str) -> String {
    let function = function(compiler, name).unwrap_or_else(|| {
        let names: Vec<_> = compiler
            .bytecode()
            .constants
            .iter()
            .filter_map(|value| match value {
                Value::Function(function) => function.debug_info.as_ref()?.name.clone(),
                _ => None,
            })
            .collect();
        panic!("no compiled function `{name}`; there are {names:?}")
    });
    disassemble(&function.instructions)
}

fn has_copy(compiler: &Compiler) -> bool {
    compiler.bytecode().constants.iter().any(|value| match value {
        Value::Function(function) => function
            .debug_info
            .as_ref()
            .and_then(|debug| debug.name.as_deref())
            .is_some_and(|name| name.contains("$s")),
        _ => false,
    })
}

const LOOKUP: &str = r#"
fn lookup(xs, pred) {
    match xs {
        [x | xx] -> if pred(x) { Some(x) } else { lookup(xx, pred) },
        _ -> None,
    }
}

fn run(i, xs) { lookup(xs, \(x) -> x + i == 0) }
"#;

#[test]
fn a_copy_for_a_lambda_is_compiled_and_its_caller_builds_no_closure() {
    let compiler = compiled(LOOKUP, true);

    let copy = asm(&compiler, "lookup$s1");
    assert!(!copy.contains("OpClosure"), "the copy builds no closure:\n{copy}");
    let run = asm(&compiler, "run");
    assert!(!run.contains("OpClosure"), "run builds no closure:\n{run}");
}

const LESS: &str = r#"
class Less<a> {
    fn less(x: a, y: a) -> Bool
}

instance Less<Int> {
    fn less(x, y) { x < y }
}

fn count_below<a: Less>(xs: List<a>, limit: a, acc: Int) -> Int {
    match xs {
        [x | rest] -> count_below(rest, limit, if less(x, limit) { acc + 1 } else { acc }),
        _ -> acc,
    }
}

fn count_from<a: Less>(xs: List<a>, limit: a) -> Int { count_below(xs, limit, 0) }

fn ints(xs: List<Int>) -> Int { count_from(xs, 3) }
"#;

#[test]
fn copies_for_a_dictionary_are_compiled_and_select_no_method() {
    let compiler = compiled(LESS, true);

    let origin = asm(&compiler, "count_below");
    assert!(origin.contains("OpTupleIndex"), "the origin selects its method:\n{origin}");
    let copy = asm(&compiler, "count_below$s1");
    assert!(!copy.contains("OpTupleIndex"), "the copy selects no method:\n{copy}");
    let wrapper = asm(&compiler, "count_from$s1");
    assert!(!wrapper.contains("OpTupleIndex"), "the wrapper's copy selects nothing:\n{wrapper}");
}

#[test]
fn a_copy_inside_a_module_is_compiled_under_the_module_name() {
    let source = r#"
module Counting {
    public fn count_where(xs, pred, acc) {
        match xs {
            [x | xx] -> count_where(xx, pred, if pred(x) { acc + 1 } else { acc }),
            _ -> acc,
        }
    }

    public fn count_equal(xs, n) { count_where(xs, \(x) -> x == n, 0) }
}
"#;
    let compiler = compiled(source, true);

    let copy = asm(&compiler, "Counting.count_where$s1");
    assert!(!copy.contains("OpClosure"), "the copy builds no closure:\n{copy}");
    let caller = asm(&compiler, "Counting.count_equal");
    assert!(!caller.contains("OpClosure"), "the caller builds no closure:\n{caller}");
}

#[test]
fn without_optimization_no_copy_is_compiled() {
    let compiler = compiled(LOOKUP, false);
    assert!(!has_copy(&compiler), "a copy was compiled without -O");
    let run = asm(&compiler, "run");
    assert!(run.contains("OpClosure"), "run builds its closure:\n{run}");
}
