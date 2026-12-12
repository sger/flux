//! Proposal 0212 S1: a recursive function is copied for a lambda or a
//! top-level function it passes on to itself unchanged. These tests read the
//! Core a `-O` build prints.

use crate::{
    compiler::Compiler,
    core::display::CoreDisplayMode,
    syntax::{lexer::Lexer, parser::Parser},
};

fn core_of(source: &str, optimize: bool) -> String {
    let mut parser = Parser::new(Lexer::new(source));
    let program = parser.parse_program();
    assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
    let mut compiler = Compiler::new_with_interner("<test>", parser.take_interner());
    compiler.compile_with_opts(&program, optimize, false).expect("the program compiles");
    compiler
        .dump_core_with_opts(&program, optimize, CoreDisplayMode::Readable)
        .expect("the Core dump succeeds")
}

/// The printed definition of `name`, up to the next one.
fn def_of<'a>(core: &'a str, name: &str) -> Option<&'a str> {
    let start = [format!("letrec {name} =\n"), format!("def {name} =\n")]
        .iter()
        .find_map(|header| core.find(header.as_str()))?;
    let rest = &core[start..];
    let end = rest[1..]
        .find("\nletrec ")
        .into_iter()
        .chain(rest[1..].find("\ndef "))
        .min()
        .map_or(rest.len(), |end| end + 1);
    Some(&rest[..end])
}

fn expect_def<'a>(core: &'a str, name: &str) -> &'a str {
    def_of(core, name).unwrap_or_else(|| panic!("no definition `{name}` in:\n{core}"))
}

const LOOKUP: &str = r#"
fn lookup(xs, pred) {
    match xs {
        [x | xx] -> if pred(x) { Some(x) } else { lookup(xx, pred) },
        _ -> None,
    }
}
"#;

#[test]
fn a_function_is_copied_for_the_lambda_it_passes_on() {
    let source = format!("{LOOKUP}\nfn run(i, xs) {{ lookup(xs, \\(x) -> x + i == 0) }}\n");
    let core = core_of(&source, true);

    let copy = expect_def(&core, "lookup$s1");
    assert!(copy.starts_with("letrec lookup$s1 =\nλxs, i."), "the copy takes i:\n{copy}");
    assert!(copy.contains("lookup$s1(xx, i)"), "the copy calls itself:\n{copy}");
    assert!(!copy.contains("pred"), "the copy calls no closure:\n{copy}");

    let run = expect_def(&core, "run");
    assert!(run.contains("lookup$s1(xs, i)"), "run calls the copy:\n{run}");
    assert_eq!(run.matches('λ').count(), 1, "run builds no closure:\n{run}");

    let lookup = expect_def(&core, "lookup");
    assert!(lookup.contains("pred(x)"), "lookup itself is unchanged:\n{lookup}");
}

#[test]
fn calls_with_one_top_level_function_share_a_copy() {
    let source = r#"
fn add_one(x) { x + 1 }

fn map_all(xs, f) {
    match xs {
        [x | xx] -> [f(x) | map_all(xx, f)],
        _ -> [],
    }
}

fn first(xs) { map_all(xs, add_one) }
fn second(xs) { map_all(xs, add_one) }
"#;
    let core = core_of(source, true);

    let copy = expect_def(&core, "map_all$s1");
    assert!(copy.starts_with("letrec map_all$s1 =\nλxs."), "the copy takes only xs:\n{copy}");
    assert!(def_of(&core, "map_all$s2").is_none(), "one copy is enough:\n{core}");
    for caller in ["first", "second"] {
        let body = expect_def(&core, caller);
        assert!(body.contains("map_all$s1(xs)"), "{caller} calls the copy:\n{body}");
    }
}

#[test]
fn nested_lambdas_each_get_a_copy_and_no_closure_is_left() {
    let source = r#"
fn fold_int(lo, hi, acc, f) {
    if lo > hi { acc } else { fold_int(lo + 1, hi, f(lo, acc), f) }
}

fn pairs(n) {
    fold_int(1, n, 0, \(x, xs) -> fold_int(x, n, xs, \(y, ys) -> ys + x * y))
}
"#;
    let core = core_of(source, true);

    expect_def(&core, "fold_int$s1");
    expect_def(&core, "fold_int$s2");
    for name in ["pairs", "fold_int$s1", "fold_int$s2"] {
        let body = expect_def(&core, name);
        assert_eq!(body.matches('λ').count(), 1, "{name} builds no closure:\n{body}");
    }
}

#[test]
fn a_parameter_a_recursive_call_changes_is_not_copied_for() {
    let source = r#"
fn alternate(xs, f, g) {
    match xs {
        [x | xx] -> [f(x) | alternate(xx, g, f)],
        _ -> [],
    }
}

fn run(xs) { alternate(xs, \(x) -> x + 1, \(x) -> x * 2) }
"#;
    let core = core_of(source, true);
    assert!(!core.contains("alternate$s"), "no copy is made:\n{core}");
}

#[test]
fn a_parameter_used_as_a_value_is_not_copied_for() {
    let source = r#"
fn tag_all(xs, f) {
    match xs {
        [x | xx] -> [(f(x), f) | tag_all(xx, f)],
        _ -> [],
    }
}

fn run(xs) { tag_all(xs, \(x) -> x + 1) }
"#;
    let core = core_of(source, true);
    assert!(!core.contains("tag_all$s"), "no copy is made:\n{core}");
}

#[test]
fn at_most_three_copies_are_made_of_one_function() {
    let source = format!(
        "{LOOKUP}
fn one(xs) {{ lookup(xs, \\(x) -> x == 1) }}
fn two(xs) {{ lookup(xs, \\(x) -> x == 2) }}
fn three(xs) {{ lookup(xs, \\(x) -> x == 3) }}
fn four(xs) {{ lookup(xs, \\(x) -> x == 4) }}
"
    );
    let core = core_of(&source, true);

    for name in ["lookup$s1", "lookup$s2", "lookup$s3"] {
        expect_def(&core, name);
    }
    assert!(def_of(&core, "lookup$s4").is_none(), "a fourth copy is made:\n{core}");
    let calls_a_closure = ["one", "two", "three", "four"]
        .iter()
        .filter(|name| expect_def(&core, name).matches('λ').count() > 1)
        .count();
    assert_eq!(calls_a_closure, 1, "one call keeps its closure:\n{core}");
}

#[test]
fn nothing_is_copied_without_optimisation() {
    let source = format!("{LOOKUP}\nfn run(i, xs) {{ lookup(xs, \\(x) -> x + i == 0) }}\n");
    let core = core_of(&source, false);
    assert!(!core.contains("lookup$s"), "no copy is made:\n{core}");
}
