//! Programs on the VM with `-g` print what they print without it.
//!
//! With `-g` the AST compiler's code runs. Without it the CFG compiler's
//! does, so a bug in the first is missed by every test that leaves `-g` out.

use crate::support::flux_runner;
use flux_runner::flux_source;

fn assert_prints(tag: &str, source: &str, expected: &[&str]) {
    for args in [&[][..], &["-g"][..]] {
        let ran = flux_source(source, tag).args(args).env("NO_COLOR", "1").run();
        assert!(ran.success, "{tag} failed with {args:?}:\n{}", ran.stderr);
        assert_eq!(ran.stdout.lines().collect::<Vec<_>>(), expected, "{tag} with {args:?}");
    }
}

#[test]
fn nested_functions_that_call_each_other_all_print_ki417() {
    assert_prints(
        "nested-all-print",
        r#"
fn main() with IO {
    fn a(n: Int) -> Int with IO {
        print("a")
        if n == 0 { 0 } else { b(n - 1) }
    }
    fn b(n: Int) -> Int with IO {
        print("b")
        c(n)
    }
    fn c(n: Int) -> Int with IO {
        print("c")
        a(n)
    }
    print(a(1))
}
"#,
        &[r#""a""#, r#""b""#, r#""c""#, r#""a""#, "0"],
    );
}

#[test]
fn nested_functions_that_call_each_other_use_the_handler_around_them() {
    assert_prints(
        "nested-own-handler",
        r#"
effect Log { note: Int -> Unit }

fn run(k: Int) -> Int with IO {
    do {
        fn up(n: Int) -> Int with Log { if n == 0 { 0 } else { down(n - 1) + 1 } }
        fn down(n: Int) -> Int with Log {
            perform Log.note(n)
            up(n)
        }
        up(k)
    } handle Log {
        note(resume, n) -> resume(print(n))
    }
}

fn main() with IO { print(run(3)) }
"#,
        &["2", "1", "0", "3"],
    );
}

/// Each function reads the two kinds of captured value in another order, so
/// a closure built with its captures in the wrong order prints something else.
#[test]
fn nested_functions_that_call_each_other_keep_their_captures_apart_ki417() {
    assert_prints(
        "nested-capture-order",
        r#"
fn run(k: Int) -> Int with IO {
    let step = k + 1
    let name = "step"
    fn up(n: Int) -> Int with IO {
        print(name)
        if n <= 0 { step } else { down(n - step) }
    }
    fn down(n: Int) -> Int with IO {
        let m = n - step
        print(m)
        up(m)
    }
    up(5)
}

fn main() with IO {
    let one = 1
    let word = "odd"
    fn even(n: Int) -> Bool with IO { if n == 0 { true } else { odd(n - one) } }
    fn odd(n: Int) -> Bool with IO {
        print(word)
        if n == 0 { false } else { even(n - one) }
    }
    print(even(3))
    print(run(1))
}
"#,
        &[r#""odd""#, r#""odd""#, "false", r#""step""#, "1", r#""step""#, "-3", r#""step""#, "2"],
    );
}

#[test]
fn nested_functions_that_call_each_other_hold_another_such_pair_ki417() {
    assert_prints(
        "nested-group-in-a-group",
        r#"
fn main() with IO {
    let base = 10
    fn outer(n: Int) -> Int with IO {
        fn ping(m: Int) -> Int with IO { if m == 0 { base } else { pong(m - 1) } }
        fn pong(m: Int) -> Int with IO {
            print("pong")
            ping(m)
        }
        if n == 0 { ping(1) } else { other(n - 1) }
    }
    fn other(n: Int) -> Int with IO {
        print("other")
        outer(n)
    }
    print(outer(1))
}
"#,
        &[r#""other""#, r#""pong""#, "10"],
    );
}

/// The class instance is a parameter of `total` that the source doesn't show.
#[test]
fn nested_functions_that_call_each_other_use_the_enclosing_class_instance_ki417() {
    assert_prints(
        "nested-class-instance",
        r#"
fn total<a: Num>(x: a, n: Int) -> a {
    fn even(acc: a, k: Int) -> a { if k == 0 { acc } else { odd(acc + x, k - 1) } }
    fn odd(acc: a, k: Int) -> a { if k == 0 { acc } else { even(acc + x, k - 1) } }
    even(x, n)
}

fn main() with IO {
    print(total(2, 3))
    print(total(0.5, 2))
}
"#,
        &["8", "1.5"],
    );
}
