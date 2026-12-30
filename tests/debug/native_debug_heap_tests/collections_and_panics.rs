use super::*;

const LOCAL_FUNCTION_PER_TURN: &str = r"fn turn(n) {
    LOCAL
}

fn loop(n, total) {
    if n == 0 { total } else { loop(n - 1, total + turn(n)) }
}

fn main() with IO {
    print(to_string(loop(SIZE, 0)))
}
";

/// A local recursive function calls itself directly, so it builds no
/// closure of itself on entry: one per entry was left behind. The same for
/// local functions that call each other, and for one that captures.
#[test]
fn a_local_function_leaves_no_closure_behind() {
    let scratch = Scratch::new("debug-heap-local-function");
    let failures: Vec<String> = [
        (
            "own",
            "fn go(i, acc) {\n        if i == 0 { acc } else { go(i - 1, acc + i) }\n    }\n    let r = go(3, n)\n    r + 0",
        ),
        (
            "captures",
            "let k = n % 2\n    fn go(i, acc) {\n        if i == 0 { acc } else { go(i - 1, acc + i + k) }\n    }\n    let r = go(3, n)\n    r + 0",
        ),
        (
            "group",
            "fn even(i) {\n        if i == 0 { 1 } else { odd(i - 1) }\n    }\n    fn odd(i) {\n        if i == 0 { 0 } else { even(i - 1) }\n    }\n    let r = even(n % 4)\n    r + 0",
        ),
    ]
    .into_iter()
    .filter_map(|(name, local)| {
        let program = LOCAL_FUNCTION_PER_TURN.replace("LOCAL", local);
        let (_, _, live) = per_thousand_cells(&scratch, name, &program);
        (live != 0).then(|| format!("{name}: {live} blocks left live per 1000 turns"))
    })
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const WIDE_ARRAY: &str = r"import Flow.Array exposing (concat)

fn build(lo, hi) {
    if hi - lo == 1 { [| [lo] |] } else {
        let mid = (lo + hi) / 2
        concat(build(lo, mid), build(mid, hi))
    }
}

fn main() with IO {
    print(len(build(0, SIZE)))
}
";

/// An array releases every element, each a list of its own. Its header
/// counted the elements to release in one byte, capped at 255, so the rest
/// stayed live; 70000 is past the 65535 a 16-bit index reaches too (KI-123).
/// Halving builds it without the quadratic copying of a `push` per element.
#[test]
fn an_array_releases_every_element() {
    let scratch = Scratch::new("debug-heap-wide-array");
    let at = |n: u64| {
        stats_of(
            &scratch,
            &format!("wide_array_{n}.flx"),
            &WIDE_ARRAY.replace("SIZE", &n.to_string()),
        )
        .2
    };
    let (one, wide) = (at(1), at(70000));
    assert_eq!(wide, one, "an array of 70000 lists left {wide} blocks live, one of 1 left {one}");
}

const CHANGE_PER_TURN: &str = r"import Flow.Array as Array

fn turns(n, xs) {
    if n == 0 { xs } else { turns(n - 1, CHANGE) }
}

fn main() with IO {
    print(Array.length(turns(SIZE, START)))
}
";

/// A change to an array nothing else refers to is made in place, so a turn
/// allocates only what it stores. `push` and `concat` double the array's
/// capacity when it is full, so the second thousand turns grow it once
/// (KI-261).
#[test]
fn a_unique_array_is_changed_in_place_ki261() {
    let scratch = Scratch::new("debug-heap-array-in-place");
    let failures: Vec<String> = [
        ("update", "Array.range(0, 100)", "Array.update(xs, n % 100, n)", 0),
        // The list each turn stores, with the one it replaces freed.
        (
            "update_boxed",
            "Array.map(Array.range(0, 100), \\x -> [x])",
            "Array.update(xs, n % 100, [n])",
            1000,
        ),
        ("push", "[||]", "Array.push(xs, n)", 1),
        // The one-element literal each turn appends.
        ("concat", "[||]", "Array.concat(xs, [|n|])", 1001),
    ]
    .iter()
    .filter_map(|(name, start, change, expected)| {
        let program = CHANGE_PER_TURN.replace("CHANGE", change).replace("START", start);
        let (allocs, _, live) = per_thousand_cells(&scratch, name, &program);
        ((allocs, live) != (*expected, 0)).then(|| {
            format!("{name}: {allocs} allocations, {live} live per 1000 turns, not {expected}, 0")
        })
    })
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const GET_OR_PER_TURN: &str = r"import Flow.Array as Array

fn turns(n, xs, total) {
    if n == 0 { total } else { turns(n - 1, xs, total + Array.get_or(xs, n % 200, 1)) }
}

fn main() with IO {
    print(turns(SIZE, Array.range(0, 100), 0))
}
";

/// `Array.get_or` gives the element or the default, with no `Some` (KI-261).
#[test]
fn get_or_allocates_nothing_ki261() {
    let scratch = Scratch::new("debug-heap-array-get-or");
    let (allocs, _, live) = per_thousand_cells(&scratch, "get_or", GET_OR_PER_TURN);
    assert_eq!((allocs, live), (0, 0), "(allocs, live) per 1000 turns");
}

const MAP_PER_TURN: &str = r"import Flow.Map exposing (set, delete, merge, size)

fn size_of(m) { size(m) }

fn wide(i, n, m) {
    if i == 0 { m } else { wide(i - 1, n, set(m, i, [n + i])) }
}

fn turn(n) {
    TURN
}

fn count(n, total) {
    if n == 0 { total } else { count(n - 1, total + turn(n)) }
}

fn main() with IO {
    print(to_string(count(SIZE, 0)))
}
";

/// A map releases its nodes, keys and values, and maps made from one
/// another release what they share once both are gone. A release freed
/// nothing under the root, which was all that kept the uncounted sharing
/// between maps safe; a map of 100 keys has branches inside branches
/// (KI-124).
#[test]
fn a_map_releases_its_nodes_keys_and_values() {
    let scratch = Scratch::new("debug-heap-map");
    let failures: Vec<String> = [
        ("built", r#"size_of(set(set({}, "a", [n]), "b", [n + 1]))"#),
        ("literal", r#"size_of({"a": [n], "b": [n + 1]})"#),
        (
            "shared",
            r#"let m1 = set({}, "a", [n])
    let m2 = set(m1, "c", [n])
    size_of(m1) + size_of(m2)"#,
        ),
        ("deleted", r#"size_of(delete(set(set({}, "a", [n]), "b", [n]), "a"))"#),
        ("merged", r#"size_of(merge(set({}, "a", [n]), set({}, "b", [n])))"#),
        ("wide", "size_of(wide(100, n, {}))"),
    ]
    .into_iter()
    .filter_map(|(name, body)| {
        let program = MAP_PER_TURN.replace("TURN", body);
        let (_, _, live) = per_thousand_cells(&scratch, name, &program);
        (live != 0).then(|| format!("{name}: {live} blocks left live per 1000 turns"))
    })
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const ALIAS_PER_TURN: &str = r"import Flow.Array as Array
import Flow.List as List
import Flow.Map as Map

fn turn(n) {
    TURN
}

fn count(n, total) {
    if n == 0 { total } else { count(n - 1, total + turn(n)) }
}

fn main() with IO {
    print(to_string(count(SIZE, 0)))
}
";

/// A call through a module alias releases what it was lent. The callee was
/// hoisted into a temporary, so Aether gave the arguments away to an
/// unknown function, and a module function that only borrows them, such as
/// `Map.set`, never released them (KI-130). `List.reverse` takes its
/// argument, so it was right before.
#[test]
fn a_call_through_a_module_alias_releases_its_arguments() {
    let scratch = Scratch::new("debug-heap-alias");
    let failures: Vec<String> = [
        ("array_push", "len(Array.push([| [n] |], [n + 1]))"),
        ("map_set", r#"Map.size(Map.set(Map.set({}, "a", [n]), "b", [n + 1]))"#),
        (
            "map_get",
            r#"let m = Map.set({}, "a", [n])
    match Map.get(m, "a") { Some(xs) -> len(xs), _ -> 0 }"#,
        ),
        ("list_reverse", "len(List.reverse([n, n + 1]))"),
    ]
    .into_iter()
    .filter_map(|(name, body)| {
        let program = ALIAS_PER_TURN.replace("TURN", body);
        let (_, _, live) = per_thousand_cells(&scratch, name, &program);
        (live != 0).then(|| format!("{name}: {live} blocks left live per 1000 turns"))
    })
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const DICTIONARY_PER_TURN: &str = r"import Flow.Monad

fn chain<f: Monad>(x: f<Int>) -> f<Int> {
    bind(fmap(x, fn(v) { v * 2 }), fn(v) { pure(v + 1) })
}

fn turn(n) {
    TURN
}

fn count(n, total) {
    if n == 0 { total } else { count(n - 1, total + turn(n)) }
}

fn main() with IO {
    print(to_string(count(SIZE, 0)))
}
";

/// A dictionary built for a call to an instance method of another module is
/// released. The method borrows a context it never reads, but its signature
/// did not reach the caller, which gave the dictionary away as to an unknown
/// function: the `Applicative` tuple and its two closures per call.
#[test]
fn a_dictionary_given_to_an_imported_instance_method_is_released_ki194() {
    let scratch = Scratch::new("debug-heap-dictionary");
    let failures: Vec<String> = [
        ("option_bind", "match bind(Some(n), fn(x) { Some(x + 1) }) { Some(v) -> v, None -> 0 }"),
        ("list_bind", "len(bind([n], fn(x) { [x, x] }))"),
        (
            "either_bind",
            r#"let e: Either<String, Int> = bind(Right(n), fn(x) { Right(x + 1) })
    match e { Right(v) -> v, Left(_) -> 0 }"#,
        ),
        ("constrained", "match chain(Some(n)) { Some(v) -> v, None -> 0 }"),
    ]
    .into_iter()
    .filter_map(|(name, body)| {
        let program = DICTIONARY_PER_TURN.replace("TURN", body);
        let (_, _, live) = per_thousand_cells(&scratch, name, &program);
        (live != 0).then(|| format!("{name}: {live} blocks left live per 1000 turns"))
    })
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const FAILED_FS_CALLS: &str = r#"import Flow.Fs as Fs
import Flow.IoError as Io

fn kind(r) with IO {
    match r {
        Ok(_) -> println("ok"),
        Err(e) -> println(Io.kind_name(Io.error_kind(e))),
    }
}

fn main() with IO {
    let base = "target/test-scratch/debug_heap_failed_fs"
    kind(Fs.remove_file(base + "/absent.txt"))
    kind(Fs.rename(base + "/absent", base + "/t"))
    kind(Fs.write_file(base + "/no/parent/f.txt", "x"))
    kind(Fs.remove_dir_all(base + "/absent"))
    kind(Fs.read_file(base + "/absent.txt"))
}
"#;

/// A failed file operation's error holds the path it was lent: the error
/// took it without counting it, so the caller's release and the error's
/// freed it twice (KI-131). `read_file` builds its error apart from the
/// others.
#[test]
fn a_failed_file_operation_counts_the_path_its_error_holds() {
    let scratch = Scratch::new("debug-heap-failed-fs");
    let (allocs, frees, live) = stats_of(&scratch, "failed_fs.flx", FAILED_FS_CALLS);
    assert_eq!(live, 0, "{allocs} allocated, {frees} freed");
}

const PANIC_PER_TURN: &str = r#"import Flow.Assert exposing (try_catch)

effect Ask {
    ask : (Int) -> Int
}

effect Tell {
    tell : (Int) -> Int
}

fn numbers(n) {
    [n, n + 1, n + 2]
}

fn explode(n) -> Int {
    if n >= 0 { panic("boom") } else { n }
}

fn boom(n) -> Int {
    let xs = numbers(n)
    let r = explode(n)
    r + len(xs)
}

fn outer(n) -> Int {
    let ys = numbers(n)
    let r = boom(n)
    r + len(ys)
}

fn before_perform(n) -> Int with Ask {
    explode(n) + perform Ask.ask(n)
}

fn after_resume(n) -> Int with Ask {
    perform Ask.ask(n) + explode(n)
}

fn under_two(n) -> Int with Ask, Tell {
    perform Tell.tell(n) + perform Ask.ask(n) + explode(n)
}

fn attempt(n) -> Int {
    let caught = try_catch(\() -> BODY)
    1
}

fn count(n, total) {
    if n == 0 { total } else { count(n - 1, total + attempt(n)) }
}

fn main() with IO {
    print(to_string(count(SIZE, 0)))
}
"#;

/// A panic caught further up releases what the frames between held. It
/// jumped straight to the catch point, past every release still to come in
/// those frames, so `boom`'s list stayed live (KI-126). What a skipped
/// `handle` builds is the effect runtime's, not a frame's (KI-133).
#[test]
#[cfg_attr(windows, ignore = "Windows catches a panic with SEH, which runs no landing pads")]
fn a_caught_panic_releases_what_the_frames_it_skipped_held() {
    let scratch = Scratch::new("debug-heap-caught-panic");
    let failures: Vec<String> = [("held_list", "boom(n)"), ("two_frames", "outer(n)")]
        .into_iter()
        .filter_map(|(name, body)| {
            let program = PANIC_PER_TURN.replace("BODY", body);
            let (_, _, live) = per_thousand_cells(&scratch, name, &program);
            (live != 0).then(|| format!("{name}: {live} blocks left live per 1000 turns"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A panic caught further up releases what a `handle` it skipped built:
/// the evidence the handle installed, which only its prompt released, and
/// the prompt's own references to the clause's `resume` and argument
/// (KI-133).
#[test]
#[cfg_attr(windows, ignore = "Windows catches a panic with SEH, which runs no landing pads")]
fn a_caught_panic_releases_what_a_skipped_handle_built() {
    let scratch = Scratch::new("debug-heap-skipped-handle");
    let failures: Vec<String> = [
        (
            "in_body",
            "before_perform(n) handle Ask { ask(resume, x) -> resume(x + 1) }",
        ),
        (
            "after_resume",
            "after_resume(n) handle Ask { ask(resume, x) -> resume(x + 1) }",
        ),
        (
            "nested",
            "(under_two(n) handle Ask { ask(resume, x) -> resume(x + 1) }) handle Tell { tell(resume, x) -> resume(x) }",
        ),
    ]
    .into_iter()
    .filter_map(|(name, body)| {
        let program = PANIC_PER_TURN.replace("BODY", body);
        let (_, _, live) = per_thousand_cells(&scratch, name, &program);
        (live != 0).then(|| format!("{name}: {live} blocks left live per 1000 turns"))
    })
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Each `RISKY` panics in a callee while its caller holds a list, SIZE times.
/// The list is an argument, so `-O` can't build it after the call, and `risky`
/// is recursive, so `-O` can't inline it into the frame that holds the list.
const CALLEE_PANICS_PER_TURN: &str = r#"import Flow.Assert exposing (try_catch)

effect Ask {
    ask : (Int) -> Int
}

effect Tell {
    tell : (Int) -> Int
}

fn numbers(n: Int) -> List<Int> { [n, n + 1, n + 2] }

fn risky(n: Int) -> Int { if n > 0 { risky(n - 1) } else { RISKY } }

fn total(xs: List<Int>, acc: Int) -> Int {
    match xs { [h | t] -> total(t, acc + h), _ -> acc }
}

fn holds(xs: List<Int>, n: Int) -> Int {
    let r = risky(n)
    total(xs, r)
}

fn asks(n: Int) -> Int with Ask, Tell { perform Tell.tell(n) + perform Ask.ask(n) }

fn clause_panics(n: Int) -> Int {
    (asks(n) handle Ask { ask(resume, x) -> risky(resume(x + 1)) })
        handle Tell { tell(resume, x) -> resume(x) }
}

fn attempt(n: Int) -> Int {
    let caught = try_catch(\() -> BODY)
    1
}

fn count(n: Int, acc: Int) -> Int {
    if n == 0 { acc } else { count(n - 1, acc + attempt(n)) }
}

fn main() with IO { print(count(SIZE, 0)) }
"#;

/// @KI-394: with `-O`, LLVM deleted the landing pads of any call it was told
/// could not unwind, and Flux told it so of `panic` and of every other runtime
/// function that panics.
#[test]
#[cfg_attr(windows, ignore = "Windows catches a panic with SEH, which runs no landing pads")]
fn a_caught_panic_releases_what_the_frames_held_with_o_ki394() {
    let scratch = Scratch::new("debug-heap-caught-panic-o");
    let held = "holds(numbers(n), n)";
    let failures: Vec<String> = [
        ("clause", "clause_panics(n)", r#"panic("boom")"#),
        ("panic", held, r#"panic("boom")"#),
        ("parse_int", held, r#"parse_int("x")"#),
        ("unwrap", held, "unwrap(None)"),
        ("divide", held, "1 / n"),
        ("no_panic", held, "n + 1"),
    ]
    .into_iter()
    .filter_map(|(name, body, risky)| {
        let program = CALLEE_PANICS_PER_TURN.replace("BODY", body).replace("RISKY", risky);
        let live_at = |turns: u64| {
            let source = program.replace("SIZE", &turns.to_string());
            stats_with(&scratch, &format!("{name}_{turns}.flx"), &source, &["-O"]).2
        };
        let (small, large) = (live_at(1000), live_at(2000));
        (small != large).then(|| format!("{name}: {small} blocks live at 1000, {large} at 2000"))
    })
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
