//! `flux fix`: the edits it makes, the ones it refuses, and what it reports.

use std::process::Command;

use crate::support::scratch::{Scratch, workspace_root};

/// What one `flux fix` left behind.
struct Fixed {
    text: String,
    stdout: String,
    stderr: String,
    success: bool,
}

fn fix_in(scratch: &Scratch, name: &str, source: &str, args: &[&str]) -> Fixed {
    let path = scratch.write(name, source);
    let output = Command::new(env!("CARGO_BIN_EXE_flux"))
        .current_dir(workspace_root())
        .env("NO_COLOR", "1")
        .arg("fix")
        .args(args)
        .arg(&path)
        .args(scratch.cache_args())
        .output()
        .expect("failed to run flux fix");
    Fixed {
        text: std::fs::read_to_string(&path).expect("the file is still there"),
        stdout: String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        stderr: String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        success: output.status.success(),
    }
}

fn fix(source: &str, args: &[&str]) -> Fixed {
    fix_in(&Scratch::new("fix"), "main.flx", source, args)
}

/// Checks that `flux fix` turns `source` into `expected`, which has no errors.
#[track_caller]
fn assert_fixed(source: &str, args: &[&str], expected: &str) -> Fixed {
    let fixed = fix(source, args);
    assert_eq!(fixed.text, expected, "\n{}{}", fixed.stdout, fixed.stderr);
    assert!(fixed.success, "{}{}", fixed.stdout, fixed.stderr);
    fixed
}

/// Checks that `flux fix` leaves `source` as it is.
#[track_caller]
fn assert_untouched(source: &str, args: &[&str]) -> Fixed {
    let fixed = fix(source, args);
    assert_eq!(fixed.text, source, "\n{}{}", fixed.stdout, fixed.stderr);
    assert!(fixed.stdout.contains("Nothing to fix"), "{}", fixed.stdout);
    fixed
}

#[test]
fn every_syntax_fix_in_one_file() {
    let source = "\
def one() -> Int { 1 }

func two() -> Int { 2 }

fun three() -> Int { 3 }

function four() -> Int { 4 }

fn sign(n: Int) -> Int {
    if n > 0 { 1 } elif n < 0 { -1 } elsif n == 0 { 0 } else { 0 }
}

fn name(n: Int) -> String {
    match n { 0 => \"zero\" | 1 -> \"one\", _ => \"many\" }
}

fn total() -> Int {
    var a = one()
    val b = two()
    const c = three()
    a + b + c + four()
}

fn main() with IO { print((total(), sign(3), name(1))) }
";
    let expected = "\
fn one() -> Int { 1 }

fn two() -> Int { 2 }

fn three() -> Int { 3 }

fn four() -> Int { 4 }

fn sign(n: Int) -> Int {
    if n > 0 { 1 } else if n < 0 { -1 } else if n == 0 { 0 } else { 0 }
}

fn name(n: Int) -> String {
    match n { 0 -> \"zero\" , 1 -> \"one\", _ -> \"many\" }
}

fn total() -> Int {
    let a = one()
    let b = two()
    let c = three()
    a + b + c + four()
}

fn main() with IO { print((total(), sign(3), name(1))) }
";
    let fixed = assert_fixed(source, &[], expected);
    assert!(fixed.stdout.starts_with("Made 12 fixes in "), "{}", fixed.stdout);
    assert!(fixed.stdout.contains("  line 1: replace `def` with `fn`\n"), "{}", fixed.stdout);
    assert!(fixed.stdout.contains("  line 14: replace `|` with `,`\n"), "{}", fixed.stdout);

    // A second run finds nothing.
    assert!(assert_untouched(expected, &[]).success);
}

#[test]
fn an_old_list_tail_is_replaced() {
    assert_fixed(
        "fn main() with IO { print([1 | None]) }\n",
        &[],
        "fn main() with IO { print([1 | []]) }\n",
    );
}

#[test]
fn comments_line_endings_and_accents_survive() {
    assert_fixed(
        "/* ééé 𝄞 */ def f() -> String { \"é\" } // var é\r\n\r\nfn main() with IO { print(f()) }",
        &[],
        "/* ééé 𝄞 */ fn f() -> String { \"é\" } // var é\r\n\r\nfn main() with IO { print(f()) }",
    );
}

#[test]
fn check_reports_the_fixes_and_writes_nothing() {
    let source = "def f() -> Int { 1 }\n\nfn main() with IO { print(f()) }\n";
    let fixed = fix(source, &["--check"]);
    assert_eq!(fixed.text, source);
    assert!(!fixed.success);
    assert!(fixed.stdout.starts_with("1 fix to make in "), "{}", fixed.stdout);
    assert!(fixed.stdout.contains("  line 1: replace `def` with `fn`\n"), "{}", fixed.stdout);

    let clean = "fn main() with IO { print(1) }\n";
    assert!(assert_untouched(clean, &["--check"]).success);
}

#[test]
fn an_error_that_cannot_be_fixed_is_printed() {
    let fixed =
        fix("def f() -> Int { missing_name(1) }\n\nfn main() with IO { print(f()) }\n", &[]);
    assert!(fixed.text.starts_with("fn f() -> Int"), "{}", fixed.text);
    assert!(!fixed.success);
    assert!(fixed.stderr.contains("missing_name"), "{}", fixed.stderr);
}

#[test]
fn a_file_that_cannot_be_read_is_an_error() {
    let output = Command::new(env!("CARGO_BIN_EXE_flux"))
        .args(["fix", "no/such/file.flx"])
        .output()
        .expect("failed to run flux fix");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("no/such/file.flx"));
}

// `|` ends the arm for the parser, but a `,` there wouldn't give `a | b` a
// meaning.
#[test]
fn a_bar_meant_as_an_operator_is_left() {
    let source =
        "fn f(a, b) { match a { 0 -> a | b, _ -> 1 } }\n\nfn main() with IO { print(f(1, 2)) }\n";
    assert!(!assert_untouched(source, &[]).success);
}

#[test]
fn guesses_are_made_only_with_all() {
    let cases = [
        (
            "fn f() -> Int { \"a\" }\n\nfn main() with IO { print(f()) }\n",
            "fn f() -> String { \"a\" }\n\nfn main() with IO { print(f()) }\n",
        ),
        (
            "fn main() with IO {\n    let amount = 1\n    print(amoun)\n}\n",
            "fn main() with IO {\n    let amount = 1\n    print(amount)\n}\n",
        ),
        (
            "fn f(n: Int) -> Int { match n { 0 -> 1; _ -> 2 } }\n\nfn main() with IO { print(f(1)) }\n",
            "fn f(n: Int) -> Int { match n { 0 -> 1, _ -> 2 } }\n\nfn main() with IO { print(f(1)) }\n",
        ),
        (
            "fn f(n: Int) -> Int {\n    switch n { 0 -> 1, _ -> 2 }\n}\n\nfn main() with IO { print(f(1)) }\n",
            "fn f(n: Int) -> Int {\n    match n { 0 -> 1, _ -> 2 }\n}\n\nfn main() with IO { print(f(1)) }\n",
        ),
    ];
    for (source, expected) in cases {
        let left = assert_untouched(source, &[]);
        assert!(!left.success);
        assert!(left.stdout.contains("run `flux fix --all`"), "{}", left.stdout);
        assert_fixed(source, &["--all"], expected);
    }
}

// The body says `String`, but the caller needs the `Int` that was declared.
#[test]
fn a_guess_that_moves_the_error_is_undone() {
    let source = "fn f() -> Int { \"a\" }\n\nfn g() -> Int { f() + 1 }\n\nfn main() with IO { print(g()) }\n";
    assert!(!assert_untouched(source, &["--all"]).success);
}

#[test]
fn an_unused_let_in_a_function_gets_an_underscore() {
    assert_fixed(
        "\
fn main() with IO {
    let unused  = 1
    let used = 2
    let go = \\n -> {
        let inner = n
        n
    }
    print(go(used))
}
",
        &[],
        "\
fn main() with IO {
    let _unused  = 1
    let used = 2
    let go = \\n -> {
        let _inner = n
        n
    }
    print(go(used))
}
",
    );
}

#[test]
fn a_let_that_may_be_used_is_left() {
    // The new name is taken.
    let taken =
        "fn f(_x: Int) -> Int {\n    let x = 1\n    _x\n}\n\nfn main() with IO { print(f(1)) }\n";
    // A top-level name can be used by another module.
    let top_level = "let limit = 10\n\nfn main() with IO { print(1) }\n";
    for source in [taken, top_level] {
        assert!(assert_untouched(source, &[]).success);
    }
}

#[test]
fn unused_imports_are_removed_and_the_others_stay() {
    let scratch = Scratch::new("fix-imports");
    scratch.write("Plain.flx", "module Plain {\n    public fn one() -> Int { 1 }\n}\n");
    scratch.write("Other.flx", "module Other {\n    public fn one() -> Int { 1 }\n}\n");
    scratch.write("Sized.flx", "module Sized {\n    public fn size() -> Int { 3 }\n}\n");
    scratch.write(
        "Derived.flx",
        "module Derived {\n    public data Colour { Red } deriving (Eq)\n}\n",
    );
    scratch.write(
        "Through.flx",
        "import Derived\n\nmodule Through {\n    public fn two() -> Int { 2 }\n}\n",
    );

    let source = "\
import Plain
import Flow.List as List
import Sized as S
import Derived
import Through
import Flow.Option exposing (..)
import Other as O // kept for later

data Box { Box }

class Sizes<a> { fn size_of(x: a) -> Int }

instance Sizes<Box> { fn size_of(x) { S.size() } }

fn main() with IO { print(1) }
";
    let fixed = fix_in(&scratch, "main.flx", source, &[]);
    let expected = "\
import Sized as S
import Derived
import Through
import Flow.Option exposing (..)
import Other as O // kept for later

data Box { Box }

class Sizes<a> { fn size_of(x: a) -> Int }

instance Sizes<Box> { fn size_of(x) { S.size() } }

fn main() with IO { print(1) }
";
    assert_eq!(fixed.text, expected, "\n{}{}", fixed.stdout, fixed.stderr);
    assert!(fixed.success, "{}", fixed.stderr);
    assert!(
        fixed.stdout.contains("  line 2: remove the unused import `Flow.List`\n"),
        "{}",
        fixed.stdout
    );
}
