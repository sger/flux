//! Proposal 0212 S1: a recursive function is copied for a lambda or a
//! top-level function it passes on to itself unchanged. These tests read the
//! Core a `-O` build prints.

use crate::{
    compiler::Compiler,
    core::display::CoreDisplayMode,
    syntax::{lexer::Lexer, parser::Parser},
};

fn core_of(source: &str, optimize: bool) -> String {
    dump_of(source, optimize, CoreDisplayMode::Readable)
}

/// The Core `source` compiles to, whose types the lint checks after each pass.
fn dump_of(source: &str, optimize: bool, mode: CoreDisplayMode) -> String {
    let mut parser = Parser::new(Lexer::new(source));
    let program = parser.parse_program();
    assert!(parser.errors.is_empty(), "parser errors: {:?}", parser.errors);
    let mut compiler = Compiler::new_with_interner("<test>", parser.take_interner());
    crate::shared::verify_each::with_enabled(|| {
        compiler.compile_with_opts(&program, optimize, false).expect("the program compiles");
    });
    compiler.dump_core_with_opts(&program, optimize, mode).expect("the Core dump succeeds")
}

/// The type of the definition `name` in the optimised program.
fn type_of(source: &str, name: &str) -> String {
    let core = dump_of(source, true, CoreDisplayMode::Debug);
    let header = format!("letrec {name} : ");
    let line = core.lines().find_map(|line| line.strip_prefix(&header));
    let line = line.unwrap_or_else(|| panic!("no definition `{name}` in:\n{core}"));
    line.trim_end_matches(" =").to_string()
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

// ── The types of a copy ──────────────────────────────────────────────────

const MAP: &str = r#"
fn map_all<a, b>(xs: List<a>, f: (a) -> b) -> List<b> {
    match xs {
        [x | rest] -> [f(x) | map_all(rest, f)],
        _ -> [],
    }
}
"#;

#[test]
fn a_copy_is_polymorphic_in_the_type_variables_its_lambda_names() {
    let source = format!(
        "{MAP}\nfn tag<k, v>(xs: List<v>, key: k) -> List<(k, v)> {{ map_all(xs, \\x -> (key, x)) }}\n"
    );
    assert_eq!(type_of(&source, "map_all$s1"), "forall a, b. (List<a>, b) -> List<(b, a)>");
}

#[test]
fn a_copy_for_a_polymorphic_function_is_shared_at_every_type() {
    let source = format!(
        "{MAP}
fn pair<c>(x: c) -> (c, c) {{ (x, x) }}
fn ints(xs: List<Int>) -> List<(Int, Int)> {{ map_all(xs, pair) }}
fn strings(xs: List<String>) -> List<(String, String)> {{ map_all(xs, pair) }}
"
    );
    assert_eq!(type_of(&source, "map_all$s1"), "forall a. (List<a>) -> List<(a, a)>");
    let core = core_of(&source, true);
    assert!(def_of(&core, "map_all$s2").is_none(), "one copy is enough:\n{core}");
}

#[test]
fn a_type_parameter_the_argument_does_not_fix_stays_one() {
    let source = r#"
fn count<a, c>(xs: List<a>, extra: c, n: Int, f: (a) -> Int) -> (Int, c) {
    match xs {
        [x | rest] -> count(rest, extra, n + f(x), f),
        _ -> (n, extra),
    }
}
fn double(x: Int) -> Int { x + x }
fn run(xs: List<Int>) -> (Int, String) { count(xs, "s", 0, double) }
fn run_float(xs: List<Int>) -> (Int, Float) { count(xs, 1.5, 0, double) }
"#;
    assert_eq!(type_of(source, "count$s1"), "forall a. (List<Int>, a, Int) -> (Int, a)");
}

#[test]
fn a_copy_for_a_dictionary_has_the_type_it_is_for() {
    let source =
        format!("{LESS}\nfn lists(xs: List<List<Int>>) -> Int {{ count_below(xs, [3], 0) }}\n");
    assert_eq!(type_of(&source, "count_below$s1"), "(List<List<Int>>, List<Int>, Int) -> Int");
}

// ── S2: a known dictionary ────────────────────────────────────────────────

const LESS: &str = r#"
class Less<a> {
    fn less(x: a, y: a) -> Bool
}

class Less<a> => Order<a> {
    fn order(x: a, y: a) -> Int
}

instance Less<Int> {
    fn less(x, y) { x < y }
}

instance Less<Bool> {
    fn less(x, y) { if x { false } else { y } }
}

instance Less<a> => Less<List<a>> {
    fn less(x, y) {
        match x {
            [a | _] -> match y { [b | _] -> less(a, b), _ -> false },
            _ -> false,
        }
    }
}

instance Order<Int> {
    fn order(x, y) { if x < y { 0 - 1 } else { 1 } }
}

fn count_below<a: Less>(xs: List<a>, limit: a, acc: Int) -> Int {
    match xs {
        [x | rest] -> count_below(rest, limit, if less(x, limit) { acc + 1 } else { acc }),
        _ -> acc,
    }
}

fn count_from<a: Less>(xs: List<a>, limit: a) -> Int { count_below(xs, limit, 0) }

fn count_ordered<a: Order>(xs: List<a>, limit: a, acc: Int) -> Int {
    match xs {
        [x | rest] -> count_ordered(rest, limit, if less(x, limit) { acc + 1 } else { acc }),
        _ -> acc,
    }
}
"#;

#[test]
fn a_function_is_copied_for_the_dictionary_it_passes_on() {
    let source = format!("{LESS}\nfn ints(xs: List<Int>) -> Int {{ count_below(xs, 3, 0) }}\n");
    let core = core_of(&source, true);

    let copy = expect_def(&core, "count_below$s1");
    assert!(
        copy.starts_with("letrec count_below$s1 =\nλxs, limit, acc."),
        "no dictionary:\n{copy}"
    );
    assert!(!copy.contains("__dict"), "the copy reads no dictionary:\n{copy}");
    assert!(copy.contains("_Less_Int_less("), "the copy calls Int's method:\n{copy}");

    let ints = expect_def(&core, "ints");
    assert!(ints.contains("count_below$s1(xs, 3, 0)"), "ints calls the copy:\n{ints}");
}

#[test]
fn a_function_that_passes_a_dictionary_to_a_copied_one_is_copied_too() {
    let source = format!("{LESS}\nfn ints(xs: List<Int>) -> Int {{ count_from(xs, 3) }}\n");
    let core = core_of(&source, true);

    let wrapper = expect_def(&core, "count_from$s1");
    assert!(wrapper.contains("count_below$s1("), "the wrapper's copy calls a copy:\n{wrapper}");
    assert!(!wrapper.contains("__dict"), "the wrapper's copy has no dictionary:\n{wrapper}");
    let ints = expect_def(&core, "ints");
    assert!(ints.contains("count_from$s1(xs, 3)"), "ints calls the wrapper's copy:\n{ints}");
}

#[test]
fn two_dictionaries_of_one_class_get_two_copies_and_one_dictionary_shares_its_copy() {
    let source = format!(
        "{LESS}
fn ints(xs: List<Int>) -> Int {{ count_below(xs, 3, 0) }}
fn more_ints(xs: List<Int>) -> Int {{ count_below(xs, 5, 0) }}
fn bools(xs: List<Bool>) -> Int {{ count_below(xs, true, 0) }}
"
    );
    let core = core_of(&source, true);

    let int_copy = expect_def(&core, "count_below$s1");
    let bool_copy = expect_def(&core, "count_below$s2");
    assert!(def_of(&core, "count_below$s3").is_none(), "a third copy is made:\n{core}");
    assert!(int_copy.contains("_Less_Int_less("), "the first copy is Int's:\n{int_copy}");
    assert!(bool_copy.contains("_Less_Bool_less("), "the second copy is Bool's:\n{bool_copy}");
    let more = expect_def(&core, "more_ints");
    assert!(more.contains("count_below$s1(xs, 5, 0)"), "Int's callers share:\n{more}");
}

#[test]
fn a_superclass_method_through_a_known_dictionary_becomes_a_direct_call() {
    let source = format!("{LESS}\nfn ints(xs: List<Int>) -> Int {{ count_ordered(xs, 3, 0) }}\n");
    let core = core_of(&source, true);

    let copy = expect_def(&core, "count_ordered$s1");
    assert!(!copy.contains("__dict"), "the copy reads no dictionary:\n{copy}");
    assert!(copy.contains("_Less_Int_less("), "the copy calls Int's method:\n{copy}");
}

#[test]
fn a_dictionary_built_from_a_known_one_is_copied_for() {
    let source =
        format!("{LESS}\nfn lists(xs: List<List<Int>>) -> Int {{ count_below(xs, [3], 0) }}\n");
    let core = core_of(&source, true);

    let copy = expect_def(&core, "count_below$s1");
    assert!(copy.contains("_less(__dict_Less_Int,"), "the copy passes Int's dictionary:\n{copy}");
    assert!(!copy.contains("__dict_Less_List"), "the copy builds no dictionary:\n{copy}");
}

#[test]
fn a_dictionary_whose_method_would_build_another_at_each_call_is_not_copied_for() {
    let source = format!(
        "{LESS}\nfn nested(xs: List<List<List<Int>>>) -> Int {{ count_below(xs, [[3]], 0) }}\n"
    );
    let core = core_of(&source, true);
    assert!(!core.contains("count_below$s"), "no copy is made:\n{core}");
}

#[test]
fn a_dictionary_parameter_passed_on_is_not_copied_for() {
    let source = format!(
        "{LESS}\nfn generic<a: Less>(xs: List<a>, limit: a) -> Int {{ count_below(xs, limit, 0) }}\n"
    );
    let core = core_of(&source, true);
    assert!(!core.contains("count_below$s"), "no copy is made:\n{core}");
}
