//! An overloaded function is copied for the types and dictionaries its calls
//! give it. These tests read the Core of a build with and without `-O`.

use super::spec_args_tests::{core_of, def_of, expect_def, type_of};

/// The Core of `source`, which is the same with `-O` in what a test looks at.
fn check(source: &str, test: impl Fn(&str)) {
    for optimize in [false, true] {
        test(&core_of(source, optimize));
    }
}

#[test]
fn a_call_at_a_known_type_uses_the_instruction() {
    let source = r#"
fn dbl<a: Add>(x: a) -> a { x + x }
fn run(n: Int) -> Int { dbl(n) }
"#;
    check(source, |core| {
        let copy = expect_def(core, "dbl$d1");
        assert!(copy.contains("IAdd(x, x)"), "the copy adds integers:\n{copy}");
        assert!(!copy.contains("__dict"), "the copy takes no dictionary:\n{copy}");
        let original = expect_def(core, "dbl");
        assert!(original.contains("__dict"), "`dbl` itself is unchanged:\n{original}");
    });
    let run = core_of(source, false);
    let run = expect_def(&run, "run");
    assert!(run.contains("dbl$d1(n)"), "the call is of the copy:\n{run}");
}

#[test]
fn a_method_of_a_class_with_a_superclass_is_the_instruction_too() {
    let source = r#"
fn poly<a: Num>(x: a) -> a { x * x - x + x }
fn run(n: Int, f: Float) -> Int { let _ = poly(f); poly(n) }
"#;
    check(source, |core| {
        let copies = [expect_def(core, "poly$d1"), expect_def(core, "poly$d2")].concat();
        for op in ["IMul", "ISub", "IAdd", "FMul", "FSub", "FAdd"] {
            assert!(copies.contains(op), "no {op} in:\n{copies}");
        }
    });
}

#[test]
fn a_copy_calls_itself_and_copies_of_what_it_calls() {
    let source = r#"
fn dbl<a: Add>(x: a) -> a { x + x }
fn times<a: Add>(n: Int, x: a) -> a { if n == 0 { x } else { times(n - 1, dbl(x)) } }
fn run() -> Int { times(3, 1) }
"#;
    check(source, |core| {
        let copy = expect_def(core, "times$d1");
        assert!(copy.contains("times$d1("), "the copy calls itself:\n{copy}");
        assert!(!copy.contains("times("), "the copy never calls `times`:\n{copy}");
        assert!(!copy.contains("dbl("), "the copy never calls `dbl`:\n{copy}");
        assert!(def_of(core, "dbl$d1").is_some(), "`dbl` is copied for it:\n{core}");
        assert!(def_of(core, "dbl$d2").is_none(), "once:\n{core}");
    });
}

#[test]
fn a_nested_function_used_at_one_type_is_only_its_copy() {
    let source = r#"
fn run(n: Int) -> Int {
    fn times<a: Add>(n: Int, x: a) -> a { if n == 0 { x } else { times(n - 1, x + x) } }
    times(n, 1)
}
"#;
    check(source, |core| {
        let run = expect_def(core, "run");
        assert!(!run.contains("__dict"), "no dictionary is left:\n{run}");
        assert!(run.contains("IAdd"), "it adds integers:\n{run}");
    });
}

#[test]
fn a_nested_function_gets_the_dictionary_of_the_one_around_it() {
    let source = r#"
fn outer<a: Add>(y: a) -> a {
    fn times<b: Add>(n: Int, x: b) -> b { if n == 0 { x } else { times(n - 1, x + x) } }
    times(3, y)
}
"#;
    let core = core_of(source, true);
    let outer = expect_def(&core, "outer");
    assert!(outer.contains("times$d1(3, y)"), "the call passes no dictionary:\n{outer}");
}

#[test]
fn a_call_whose_dictionary_is_not_known_passes_it() {
    let source = r#"
fn dbl<a: Add>(x: a) -> a { x + x }
fn quad<a: Add>(x: a) -> a { dbl(dbl(x)) }
"#;
    check(source, |core| {
        assert!(!core.contains("$d1"), "nothing says which copy to make:\n{core}");
    });
}

#[test]
fn a_function_is_copied_for_three_types_at_most() {
    let source = r#"
fn same<a: Eq>(x: a, y: a) -> Bool { x == y }
fn run() -> Bool {
    same(1, 2) && same(1.5, 2.5) && same("a", "b") && same(true, false)
}
"#;
    check(source, |core| {
        assert!(def_of(core, "same$d3").is_some(), "three copies:\n{core}");
        assert!(def_of(core, "same$d4").is_none(), "and no fourth:\n{core}");
    });
}

// ── A program's own classes ──────────────────────────────────────────────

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

    let copy = expect_def(&core, "count_below$d1");
    assert!(
        copy.starts_with("letrec count_below$d1 =\nλxs, limit, acc."),
        "no dictionary:\n{copy}"
    );
    assert!(!copy.contains("__dict"), "the copy reads no dictionary:\n{copy}");
    assert!(copy.contains("_Less_Int_less("), "the copy calls Int's method:\n{copy}");

    let ints = expect_def(&core, "ints");
    assert!(ints.contains("count_below$d1(xs, 3, 0)"), "ints calls the copy:\n{ints}");
}

#[test]
fn a_function_that_passes_a_dictionary_to_a_copied_one_is_copied_too() {
    let source = format!("{LESS}\nfn ints(xs: List<Int>) -> Int {{ count_from(xs, 3) }}\n");
    let core = core_of(&source, true);

    let wrapper = expect_def(&core, "count_from$d1");
    assert!(wrapper.contains("count_below$d1("), "the wrapper's copy calls a copy:\n{wrapper}");
    assert!(!wrapper.contains("__dict"), "the wrapper's copy has no dictionary:\n{wrapper}");
    let ints = expect_def(&core, "ints");
    assert!(ints.contains("count_from$d1(xs, 3)"), "ints calls the wrapper's copy:\n{ints}");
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

    let int_copy = expect_def(&core, "count_below$d1");
    let bool_copy = expect_def(&core, "count_below$d2");
    assert!(def_of(&core, "count_below$d3").is_none(), "a third copy is made:\n{core}");
    assert!(int_copy.contains("_Less_Int_less("), "the first copy is Int's:\n{int_copy}");
    assert!(bool_copy.contains("_Less_Bool_less("), "the second copy is Bool's:\n{bool_copy}");
    let more = expect_def(&core, "more_ints");
    assert!(more.contains("count_below$d1(xs, 5, 0)"), "Int's callers share:\n{more}");
}

#[test]
fn a_superclass_method_through_a_known_dictionary_becomes_a_direct_call() {
    let source = format!("{LESS}\nfn ints(xs: List<Int>) -> Int {{ count_ordered(xs, 3, 0) }}\n");
    let core = core_of(&source, true);

    let copy = expect_def(&core, "count_ordered$d1");
    assert!(!copy.contains("__dict"), "the copy reads no dictionary:\n{copy}");
    assert!(copy.contains("_Less_Int_less("), "the copy calls Int's method:\n{copy}");
}

#[test]
fn a_dictionary_built_from_a_known_one_is_copied_for() {
    let source =
        format!("{LESS}\nfn lists(xs: List<List<Int>>) -> Int {{ count_below(xs, [3], 0) }}\n");
    let core = core_of(&source, true);

    let copy = expect_def(&core, "count_below$d1");
    assert!(copy.contains("_less(__dict_Less_Int,"), "the copy passes Int's dictionary:\n{copy}");
    assert!(!copy.contains("__dict_Less_List"), "the copy builds no dictionary:\n{copy}");
}

#[test]
fn a_dictionary_whose_method_would_build_another_at_each_call_is_not_copied_for() {
    let source = format!(
        "{LESS}\nfn nested(xs: List<List<List<Int>>>) -> Int {{ count_below(xs, [[3]], 0) }}\n"
    );
    let core = core_of(&source, true);
    assert!(!core.contains("count_below$d"), "no copy is made:\n{core}");
}

#[test]
fn a_dictionary_parameter_passed_on_is_not_copied_for() {
    let source = format!(
        "{LESS}\nfn generic<a: Less>(xs: List<a>, limit: a) -> Int {{ count_below(xs, limit, 0) }}\n"
    );
    let core = core_of(&source, true);
    assert!(!core.contains("count_below$d"), "no copy is made:\n{core}");
}

#[test]
fn a_copy_for_a_dictionary_has_the_type_it_is_for() {
    let source =
        format!("{LESS}\nfn lists(xs: List<List<Int>>) -> Int {{ count_below(xs, [3], 0) }}\n");
    assert_eq!(type_of(&source, "count_below$d1"), "(List<List<Int>>, List<Int>, Int) -> Int");
}
