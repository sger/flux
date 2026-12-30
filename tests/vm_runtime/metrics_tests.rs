//! `flux --metrics` (proposal 0190 S11): what it writes, and that it writes
//! the same counts on every run.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

use crate::support::scratch::{Scratch, workspace_root};

const PROGRAM: &str = r#"
fn square(x: Int) -> Int {
    x * x
}

fn sum_squares(xs: List<Int>) -> Int {
    match xs {
        [h | t] -> square(h) + sum_squares(t),
        _ -> 0,
    }
}

fn main() with IO {
    print(sum_squares([1, 2, 3, 4]))
}
"#;

fn run(scratch: &Scratch, program: &Path, metrics: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flux"))
        .current_dir(workspace_root())
        .arg(program)
        .args(["--metrics", metrics.to_str().unwrap()])
        .args(args)
        .args(scratch.cache_args())
        .output()
        .expect("run flux")
}

fn read(metrics: &Path) -> BTreeMap<String, u64> {
    std::fs::read_to_string(metrics)
        .unwrap_or_else(|e| panic!("read {}: {e}", metrics.display()))
        .lines()
        .map(|line| {
            let (key, value) = line.split_once('\t').expect("key<TAB>value");
            (key.to_string(), value.parse().expect("a count"))
        })
        .collect()
}

fn metrics_of(source: &str, args: &[&str]) -> BTreeMap<String, u64> {
    let scratch = Scratch::new("metrics");
    let program = scratch.write("main.flx", source);
    let metrics = scratch.join("metrics.tsv");
    let output = run(&scratch, &program, &metrics, args);
    assert!(output.status.success(), "flux failed: {}", String::from_utf8_lossy(&output.stderr));
    read(&metrics)
}

#[test]
fn metrics_has_every_count() {
    let metrics = metrics_of(PROGRAM, &["--no-cache"]);
    let keys: Vec<&str> = metrics.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "aether_allocs",
            "aether_drops",
            "aether_dups",
            "aether_reuses",
            "bytecode_bytes",
            "compiler_allocs",
            "core_size",
            "core_unsolved_types",
            "core_untyped_binders",
            "vm_allocs",
            "vm_instructions",
        ]
    );
    assert!(metrics["vm_instructions"] > 0);
    assert!(metrics["core_size"] > 0);
}

#[test]
fn metrics_repeat_on_every_run() {
    let first = metrics_of(PROGRAM, &["--no-cache"]);
    let second = metrics_of(PROGRAM, &["--no-cache"]);
    for (key, value) in &first {
        // The allocator's counts move a little between runs, which is why
        // verify gives them a tolerance.
        if key.ends_with("_allocs") && !key.starts_with("aether") {
            let other = second[key] as f64;
            assert!((*value as f64 - other).abs() <= other * 0.01, "{key}: {value} vs {other}");
        } else {
            assert_eq!(*value, second[key], "{key}");
        }
    }
}

#[test]
fn metrics_core_size_is_counted_after_optimization() {
    let source = r#"
fn answer() -> Int {
    (1 + 2) * (3 + 4) + (5 + 6) * (7 + 8)
}

fn main() with IO {
    print(answer())
}
"#;
    let plain = metrics_of(source, &["--no-cache"]);
    let optimized = metrics_of(source, &["--no-cache", "--optimize"]);
    assert!(
        optimized["core_size"] < plain["core_size"],
        "optimized {} against plain {}",
        optimized["core_size"],
        plain["core_size"]
    );
}

#[test]
fn metrics_bytecode_counts_the_entry_files_functions() {
    let scratch = Scratch::new("metrics");
    let program = scratch.write("main.flx", PROGRAM);
    let metrics = scratch.join("metrics.tsv");
    let output = run(&scratch, &program, &metrics, &["--no-cache", "--stats"]);
    assert!(output.status.success());
    // `--stats` counts `<main>`'s instructions only.
    let stderr = String::from_utf8_lossy(&output.stderr);
    let main_bytes: u64 = stderr
        .lines()
        .find(|line| line.contains("instructions") && line.ends_with("bytes"))
        .and_then(|line| line.split_whitespace().rev().nth(1))
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no instruction bytes in --stats:\n{stderr}"));
    assert!(read(&metrics)["bytecode_bytes"] > main_bytes);
}

#[test]
fn metrics_of_a_failing_program_keep_the_compile_time_counts() {
    let scratch = Scratch::new("metrics");
    let program = scratch.write("main.flx", "fn main() with IO {\n    panic(\"stop\")\n}\n");
    let metrics = scratch.join("metrics.tsv");
    let output = run(&scratch, &program, &metrics, &["--no-cache"]);
    assert!(!output.status.success());
    let metrics = read(&metrics);
    assert!(metrics.contains_key("core_size"));
    assert!(!metrics.contains_key("vm_instructions"));
}

#[test]
fn metrics_are_written_with_the_cache_on() {
    let scratch = Scratch::new("metrics");
    let program = scratch.write("main.flx", PROGRAM);
    let cold = scratch.join("cold.tsv");
    let warm = scratch.join("warm.tsv");
    // The first run fills the cache and the second could reuse it, but
    // `--metrics` compiles everything both times.
    assert!(run(&scratch, &program, &cold, &[]).status.success());
    assert!(run(&scratch, &program, &warm, &[]).status.success());
    let (cold, warm) = (read(&cold), read(&warm));
    assert_eq!(cold["core_size"], warm["core_size"]);
    assert_eq!(cold["bytecode_bytes"], warm["bytecode_bytes"]);
    assert_eq!(cold["vm_instructions"], warm["vm_instructions"]);
}

#[test]
fn metrics_leave_out_the_run_counts_of_a_program_that_reads_the_clock() {
    // Whether a 1 ms deadline has passed when `select` checks it depends on
    // the machine's load, and so does how many instructions the run takes.
    let source = r#"
import Flow.Async as Async
import Flow.Channel as Channel
import Flow.Event as Event

fn wait(ch: Channel<Int>) -> Int with Async {
    select {
        recv ch as _ -> 0,
        after 1 -> 1
    }
}

fn body() -> Int with Async {
    wait(Channel.make(0))
}

fn main() with IO {
    print(Async.run_async(body))
}
"#;
    let metrics = metrics_of(source, &["--no-cache"]);
    assert!(metrics.contains_key("core_size"));
    assert!(!metrics.contains_key("vm_instructions"), "{metrics:?}");
}

/// Four times the functions should take about four times the allocations. A
/// pass that looks at every other function for each one takes about sixteen.
#[test]
fn compiler_allocations_grow_with_the_number_of_functions_ki154() {
    let scratch = Scratch::new("metrics");
    let allocations = |name: &str, functions: usize| {
        let mut source = String::new();
        for i in 0..functions {
            source.push_str(&format!("fn f{i}(x) {{\n    x + {i}\n}}\n\n"));
        }
        source.push_str(&format!("fn main() with IO {{\n    print(f{}(1))\n}}\n", functions - 1));
        let program = scratch.write(&format!("{name}.flx"), &source);
        let metrics = scratch.join(&format!("{name}.tsv"));
        let output = run(&scratch, &program, &metrics, &[]);
        assert!(output.status.success(), "flux: {}", String::from_utf8_lossy(&output.stderr));
        read(&metrics)["compiler_allocs"]
    };

    // The first run fills the cache with the library, so the others count only the program.
    allocations("warm_up", 1);
    let one = allocations("one", 1);
    let few = allocations("few", 250) - one;
    let many = allocations("many", 1000) - one;
    assert!(many < few * 6, "250 functions take {few} allocations and 1,000 take {many}");
}

/// The VM's allocations for `source`, with `TURNS` replaced by a small number
/// and by one that is 1,000 larger.
fn allocations_of_1000_more_turns(source: &str) -> u64 {
    let allocations = |turns: &str| {
        let metrics = metrics_of(&source.replace("TURNS", turns), &["--no-cache"]);
        metrics["vm_allocs"]
    };
    let few = allocations("1000");
    allocations("2000").saturating_sub(few)
}

/// Finding the matching arm compares constructors, and a constructor without
/// fields needs no memory.
#[test]
fn a_constructor_test_allocates_nothing_ki277() {
    let more = allocations_of_1000_more_turns(
        r#"
data Color { Red, Green, Blue }

fn total(n: Int, color: Color) -> Int {
    if n == 0 { 0 } else {
        match color {
            Red -> 1 + total(n - 1, Green),
            Green -> 2 + total(n - 1, Blue),
            Blue -> 3 + total(n - 1, Red),
        }
    }
}

fn main() with IO {
    print(total(TURNS, Red))
}
"#,
    );
    assert!(more < 100, "1,000 more turns make {more} more allocations");
}

/// A function that calls itself in tail position is a loop: a turn moves the
/// arguments and starts again.
#[test]
fn a_self_tail_call_allocates_nothing_ki278() {
    let more = allocations_of_1000_more_turns(
        r#"
fn turn(n: Int, acc: Int) -> Int {
    if n == 0 { acc } else { turn(n - 1, acc + 1) }
}

fn main() with IO {
    print(turn(TURNS, 0))
}
"#,
    );
    assert!(more < 100, "1,000 more turns make {more} more allocations");
}

/// Reading a parameter, passing it on and looking inside it only move a
/// value that already exists.
#[test]
fn moving_a_value_allocates_nothing_ki276() {
    let more = allocations_of_1000_more_turns(
        r#"
data Tree { Leaf, Node(Tree, Int, Tree) }

fn first(xs: List<Int>) -> Int { match xs { [x | _] -> x, _ -> 0 } }
fn top(tree: Tree) -> Int { match tree { Node(_, n, _) -> n, Leaf -> 0 } }
fn inside(found: Option<Int>) -> Int { match found { Some(n) -> n, None -> 0 } }
fn left(pair: (Int, Int)) -> Int { pair.0 }
fn same(text: String, items: Array<Int>, n: Int) -> Int { if text == "a" { n } else { 0 } }

fn total(
    n: Int, xs: List<Int>, tree: Tree, found: Option<Int>, pair: (Int, Int),
    text: String, items: Array<Int>, f: (Int) -> Int
) -> Int {
    if n == 0 { 0 } else {
        let here = first(xs) + top(tree) + inside(found) + left(pair) + same(text, items, 1) + f(n)
        here + total(n - 1, xs, tree, found, pair, text, items, f)
    }
}

fn main() with IO {
    let k = 2
    print(total(TURNS, [1, 2], Node(Leaf, 3, Leaf), Some(4), (5, 6), "a", [|7|], \(x: Int) -> x + k))
}
"#,
    );
    assert!(more < 100, "1,000 more turns make {more} more allocations");
}
