- Feature Name: `verification_toolkit`
- Start Date: 2026-10-16
- Proposal PR:
- Flux Issue:
- Status: Implemented: S1–S17 done (2026-11-22)
- Depends on: [0138](0138_flux_parity_ways.md) (parity ways and `flux parity-check`), [0188](../0188_flux_debugger.md) S6b (the debug parity harness, `// dbg:` fixtures)
- Relates to: [0188](../0188_flux_debugger.md) S9c (`llvm_g` and the guide in `xtask verify`)

# Proposal 0190: Verification toolkit — failing parity, optimizer ways, dump comparison, fuzzing

## Summary
[summary]: #summary

`cargo xtask verify` gains what other compilers' pre-merge checks already have:

- **Every parity failure fails the run** (S1). Known gaps are recorded per way in
  the fixture with `// skip-way:`, as Zig's behavior tests do (S2).
- **The optimizer is executed.** New `vm_opt` and `llvm_opt` ways run every parity
  fixture under `--optimize`, as GHC's testsuite runs each test in several ways (S3).
- **Dumps are compared by content.** Today they are compared by status only.
  `--cmp` fails a refactor that changes any Core or CFG dump, as Go's
  `toolstash -cmp` does. A determinism check comes first (S4).
- **Debugger fixtures carry expected text.** `// dbg-check:` lines catch a bug that
  the VM debugger and lldb share, as rustc's `lldb-check` lines do (S5).
- **A differential fuzzer** generates well-typed programs and runs them through
  parity, as Csmith and YARPGen do for C compilers (S8). A reducer shrinks what it
  finds (S9).

What S1–S4 found reordered the rest (§17). The cheap checks found the bugs: S1
and S2 turned up 11 hidden parity failures, and S4's first run found
non-deterministic CFG lowering. The 6½ minutes of opt ways found nothing. So
cheap invariants come next:

- **Skips are checked** (S5). A skipped way that starts passing is reported, and
  every KI a skip names must still be open, as lit's `XFAIL` and pytest's strict
  `xfail` do.
- **Dumps get a second, normalized hash**, verify checks determinism on a sample,
  and Aether and LIR dumps are swept too (S6).
- **Semantics-preserving rewrites** of existing fixtures, such as reordering
  top-level definitions, must not change their output (S7), as EMI testing does.
- **Behaviour against the base compiler** (S10) and **a faster verify** (S11).
- `// dbg-check:` moves last (S12): debug parity already agrees 21/21.

**The goal is a support census, not only a merge gate** (S16, §16). verify
executes 427 of the 1,521 `.flx` files in the repository; the rest are only
compiled. `cargo xtask census` runs every file on `vm`, `llvm`, `vm_opt` and
`llvm_opt`, sorts each result into a class (works, wrong, expected error,
rejected, crashed, compile-only, not run), tags each file with the language
features it uses, and joins every failure to a KI. The result is a feature ×
way support matrix, as test262.fyi gives for JavaScript engines, and a list of
unfiled failures. S16 comes first after S4.

A survey of other compilers' checks added three more (§13–§15):

- **Optimization bisection** (S13), as LLVM's `-opt-bisect-limit`: an opt-way
  mismatch is narrowed to the one rewrite that causes it.
- **IR checks after every pass** (S14), as rustc's `-Zvalidate-mir` and GHC's
  `-dcore-lint`, with a LIR verifier, which Flux lacks.
- **Garbage-free checks** (S15): leaks and lost reuse fail a run, which no parity
  way can see today.

## Motivation
[motivation]: #motivation

### What exists today

`cargo xtask verify <tag> [--base <tag>]` (`xtask/src/verify.rs`) runs:

1. `cargo fmt --check` and `cargo clippy -D warnings`.
2. The suite, `cargo test --all --all-features --no-fail-fast`.
3. Three compile-only sweeps of every `.flx` file under `examples/`, `tests/` and
   `lib/` (`xtask/src/sweep.rs`):
   - `cfg`: `--dump-cfg`
   - `core`: `--dump-core`
   - `core-opt`: `--optimize --dump-core`

   With `--base`, each sweep is compared with the base tag's (`xtask/src/compare.rs`).
4. Three `flux parity-check` runs (`src/parity/`):
   - `vm,vm_cached,vm_strict,llvm` over `tests/programs/type_classes`, `tests/programs/generics`,
     `tests/flux` and `tests/parity`
   - `llvm,llvm_g` over `examples/guide`
   - `vm_debug,llvm_debug` over `tests/parity_debug`

### What it misses

- **Expected-output failures pass.** `parity()` in `verify.rs` counts lines that
  start with `MISMATCH` and discards the exit code of `parity-check`. Verdicts
  print as `EXPECTED_OUTPUT_MISMATCH` (`src/parity/report.rs`), so a fixture whose
  expected stdout no longer matches, or an `expect: success` fixture that fails,
  never fails verify. This applies even in the `-g` and debug steps, which
  otherwise fail on a mismatch.
- **The main parity step never fails.** It records a note: "compare with the
  base's parity log". A known divergence can only be recorded by skipping the
  whole fixture (`// skip:`). verify passes `--ways`, which overrides each
  fixture's `// parity:` line, so a fixture cannot say "this way only".
- **The optimizer is never run.** `--optimize` appears only in the `core-opt` sweep,
  which compiles and dumps. No parity way passes it (`build_way_args` in
  `src/parity/runner.rs`), and a single file run applies no package profile. A
  miscompile under `--optimize` is found only if someone runs it by hand.
- **Dump changes go unnoticed.** `compare.rs` reads only `results.tsv` (status and
  diagnostic codes). The `runs/*.txt` files keep the last 40 lines of a dump and are
  never compared. A refactor that changes the Core of every program, but still
  compiles them, passes.
- **The two debuggers can agree and both be wrong.** Debug parity compares the VM
  debugger's transcript with lldb's (`outputs_match`, `src/parity/debug.rs`). There
  is no expected transcript, so a bug in the shared debug-info model
  (`src/debuginfo/`) that both engines read shows the same wrong value on both
  sides.
- **Parity sees only hand-written programs.** There is no generator, fuzzer or
  property-test crate in the workspace. The roughly 140 fixtures in `tests/parity/`
  cover the cases someone thought of.

## Guide-level explanation
[guide-level-explanation]: #guide-level-explanation

### A known divergence

A fixture that the native backend gets wrong, tracked as KI-091:

```flux
// skip-way: llvm, llvm_opt: KI-091 Float formatting of -0.0
fn main() with IO {
    print(0.0 * -1.0)
}
```

`parity-check` runs the other ways, prints
`SKIP_WAY tests/parity/neg_zero.flx llvm: KI-091 …` and counts it under
`SkippedWays:` in the summary. When KI-091 is fixed, the line is deleted. A
mismatch in any way that is not skipped fails verify.

### A refactor that should change nothing

```
cargo xtask verify main --skip-suite                  # once, on main
cargo xtask verify my-refactor --base main --cmp
```

`--cmp` compares every Core and CFG dump byte for byte with main's and fails on
the first difference. It prints the file, the first differing line, and a few
lines of context from each side. Without `--cmp`, changed dumps are counted in a
note.

### A debugger fixture with expected text

```flux
// dbg: break 14
// dbg: continue
// dbg: locals
// dbg: bt
…
fn main() {
    let offset = 10
    let shifted = map([1, 2], \x -> {
        let moved = x + offset
        …
}

// dbg-check: stop <lambda closures.flx:13:31> closures.flx:14
// dbg-check: offset = 10 (captured)
// dbg-check: x = 1
// dbg-check: frame <lambda closures.flx:13:31> closures.flx:14
// dbg-check: frame <library>
// dbg-check: frame main closures.flx:13
```

Both engines must still agree with each other. Each must also show the
`dbg-check` lines in order, each as a whole line of its reduced transcript.
`--bless` writes them from the VM debugger's transcript, at the end of the
file, where they move none of the lines the script names.

### Fuzzing

```
cargo xtask fuzz --seed 1 --count 200
cargo xtask fuzz reduce <store>/fuzz_1/mismatch/case_37.flx
```

The first command writes 200 generated programs and runs them with
`vm,llvm,vm_opt,llvm_opt`. Mismatches are copied to `mismatch/`. The second
command shrinks one of them to the smallest program that still mismatches in the
same way. Once the bug is fixed, the result goes to `tests/parity/` as a fixture.

## Reference-level explanation
[reference-level-explanation]: #reference-level-explanation

### §1 Counting parity failures

`parity()` in `xtask/src/verify.rs` returns `ParityCounts { mismatches, expected, exit }`:

- `mismatches` counts lines starting with `MISMATCH`.
- `expected` counts lines starting with `EXPECTED_OUTPUT_MISMATCH`.
- `exit` is the exit code that `run_tee` (`xtask/src/proc.rs`) already returns.

A parity step fails when any count is non-zero or the exit code is. `parity-check`
exits 1 on any mismatch, or when nothing passed (`src/parity/cli.rs`). The outcome
line names both counts.

### §2 `// skip-way:`

- **Syntax:** `// skip-way: <way>[, <way>…]: <reason>`, in the fixture header. It may
  be repeated. The reason must name a KI. `parse_fixture_meta`
  (`src/parity/fixture.rs`) rejects a skip-way line without `KI-` so that skips are
  never anonymous.
- **Meaning:** the named ways are removed from that fixture's way list after
  `--ways` is applied. Unlike `// parity:`, the directive holds when `--ways` is
  given.
  - If fewer than two ways are left and the fixture declares no expected output,
    the verdict is `SKIP`.
  - If it declares expected output, the remaining way is still checked against it.
- **Report:**
  - one `SKIP_WAY <file> <way>: <reason>` line per skipped way;
  - `SkippedWays: n` in the summary.
- **Migration:**
  - Whole-fixture `// skip:` lines become `// skip-way:` where only one backend is
    affected. `ki_073_result_selection_through_constrained_fn.flx` is the first
    candidate. The TCP fixtures stay `// skip:` because they need the network.
  - Every `MISMATCH` left in the main parity run is then either fixed or recorded
    with `// skip-way:` and a KI. Only after that does verify's main parity step
    switch from `note` to `record`.
- **Documentation:** `tests/parity/CONVENTION.md` documents the directive.

### §3 Optimizer ways

- **Ways:** `Way::VmOpt` (`vm_opt`) and `Way::LlvmOpt` (`llvm_opt`) are added to
  `src/parity/mod.rs`, in `Display` and `parse`. `build_way_args` pushes
  `--optimize` for both.
- **Opt check:** modelled on the strict check in `check_file`
  (`src/parity/cli.rs`). Each opt way is compared with its plain way on:
  - `exit_kind`,
  - normalized stdout,
  - normalized stderr when either run failed.

  Opt ways also take part in the ordinary cross-way comparison.
- **verify:** the main parity ways become
  `vm,vm_cached,vm_strict,vm_opt,llvm,llvm_opt`, which is two more runs per
  fixture. A native `--optimize` build is the slowest of these.
- **Measured cost (2026-10-17, S3):** `tests/parity` took 4:49 with the four
  ways before S3 and 8:34 with six, about 78% longer. The main parity step over
  its four directories took 15:15, which puts the four-way step at about 8:35.
  The opt ways therefore add roughly 6½ minutes to a verify run. A
  `--skip-suite --skip-sweeps` run took 20:58 in all. The ways stay in the
  default set for now; verify prints each step's time, so the cost stays
  visible.

### §4 Content comparison and determinism

- **Sweep output:** `sweep_file` (`xtask/src/sweep.rs`) hashes each file's full
  stdout (FNV-1a, 64-bit) into `<sweep>/hashes.tsv`, with its bytes and lines.
  The dumps themselves are not kept. Measured on 2026-10-17, a CFG dump is about
  2.7 MB, most of it the prelude, and a Core dump about 65 KB. Full dumps of the
  1,521-file corpus would take about 4.4 GB per tag. Each sweep keeps the
  compiler it ran, so a dump can be produced again. `runs/` and `results.tsv` are
  unchanged.
- **`cargo xtask compare <base> <head> --content`:** for each file on both sides
  whose status is `ok` on both, it compares the dumps' hashes.
  - For up to 20 changed files, it reruns the base sweep's and the head sweep's
    compilers on the file and prints the first differing line, with three lines
    of context from each side.
  - The full list goes to `<head>/content_diff.txt`.
  - It exits 1 on a changed dump as well as on a status failure.
- **`cargo xtask verify --cmp`:** with `--base`, content changes are always
  counted in a note. With `--cmp` they record a failure.
- **Determinism, a precondition for `--cmp`:**
  - `cargo xtask sweep --determinism --mode <m>` runs the same sweep twice, into
    `<out>_a` and `<out>_b`, with the same binary, then compares them with
    `--content`.
  - A difference is a bug, such as `HashMap` iteration order or fresh-name
    counters that depend on scheduling. It is either fixed in the dump printer or
    filed as a KI.
  - This command is not run by verify, because it doubles the cost of a sweep.
    §9 adds a sampled check that verify does run.
  - **Found on S4's first run:** 900 of the `cfg` sweep's dumps changed against
    a base built from the same source. Core lowering to CFG (`src/core/to_ir/`)
    gave every named function a `LoadName` per top-level function, in
    `HashMap` order, which differs from run to run. They are now emitted in
    binder order, with a unit test that lowers one program nine times.

### §5 `// dbg-check:`

- **Syntax:** `// dbg-check: <text>`, in the header of a `tests/parity_debug/`
  fixture. It may be repeated, and is parsed next to `debug_script()`
  (`src/parity/debug.rs`).
- **Semantics:** FileCheck's `CHECK`. The checks must match lines of the reduced
  transcript, in order, each as a substring of a later line than the previous
  check matched. The reduced transcript is what `normalize_vm` / `normalize_lldb`
  produce and what the cross comparison sees.
- **Where it is checked:**
  - `check_file` checks `vm_debug` and `llvm_debug` independently. The first check
    that does not match gives `EXPECTED_OUTPUT_MISMATCH`, naming the way and the
    check.
  - `tests/debug/parity_debug_tests.rs` applies the same checks.
- **Coverage:** all 21 existing fixtures gain checks for their stops, the frames of
  each `bt`, and the locals of each `locals`. The format is documented in
  `tests/parity_debug/README.md`.

**As built (S12, 2026-11-22).** Three things differ from the plan above:
- **The checks go at the end of the file, not in the header.** A script's
  `// dbg: break 14` names a line, so lines added above the program would move
  it. They are read from every line, as `// dbg:` lines are
  (`debug::debug_checks`).
- **A check is a whole line of the reduced transcript (both trimmed), not a
  substring.** A check `a = 1` would otherwise pass for `a = 10`. The rest is
  FileCheck's rule: in order, each on a later line than the check before it
  (`debug::first_failed_check`). The lines between are what lets one list hold
  for both debuggers: native code may show a variable the VM has moved, or a
  handler's frame under a tail resume, as `outputs_match` allows.
- **The checks are blessed, not written by hand.** `parity-check --bless`
  writes vm_debug's reduced transcript as the checks when both debuggers
  succeed and agree, replacing the block the file ended with. It refuses a
  file with a check anywhere else. So each fixture pins its whole transcript:
  stops, frames, variables, threads, handlers and `finished`.

Where they are checked:
- In parity, `judge` checks each debug way on its own once the two agree. The
  first check one lacks gives `EXPECTED_OUTPUT_MISMATCH`, which reads
  `<way>: // dbg-check: <check> (check n of m)` against that way's transcript.
  A skipped `llvm_debug` (no lldb) is not checked.
- `parity_debug_tests` applies the same checks. It also fails a fixture with
  none, so a new fixture is pinned when it is added.

Blessing found one reducer bug. The VM's transcript sorted the values of
`locals` and of a `print` after it as one group, where lldb's prompt ends a
group at each command. `outputs_match` compares a run of values as a set, so
it never showed. `normalize_vm` now ends a group at each `> command` echo.

The 22 fixtures (one was added after this section was written) gained 190
check lines. The checks add no runs, so debug parity costs what it did.

### §6 The generator

- **Location:** `xtask/src/fuzz/`. Like the rest of xtask it uses only the
  standard library, so `cargo xtask` still builds in seconds.
  - `xtask/src/rng.rs`: splitmix64, shared with `rewrite` (§10). The same seed
    always gives the same programs, on every platform.
  - `generate.rs`: a type-directed generator (`gen` is a reserved word in Rust
    2024). It keeps an environment of typed variables and functions, and builds
    an expression of a requested type within a depth budget, preferring
    variables in scope so that values flow. Case `i` of seed `s` is seeded from
    `s` and a hash of `i`, so one case can be regenerated alone.
- **Types:** `Int`, `Bool`, `String`, `Option<T>`, two or three generated `data`
  types (with fields), tuples, lists.
- **Forms:**
  - `let`;
  - `if`;
  - `match`, exhaustive by construction: one arm per constructor, or a final
    wildcard;
  - lambdas that capture, with `map`, `filter` and folds;
  - top-level functions;
  - the pipe operator;
  - string interpolation;
  - recursion through a function whose first argument is an `Int` that decreases
    by a positive literal and is guarded by `if n <= 0`.
- **Observability:** `main` is `fn main() with IO`. Every binding a function
  computes is printed, so a wrong value shows up in stdout and not only in the
  program's final result.
- **Safety:**
  - Divisors and moduli are non-zero literals.
  - Literals stay below 100 and every `*` is reduced `% 9973`, so no value gets
    near the backends' different Int widths (KI-038, KI-039).
  - Runtime errors are allowed: parity compares `exit_kind`, and stderr when a run
    fails. Each program's header is `// expect: any`.
- **What open KIs leave out:** helpers are pure and only `main` prints, since a
  lambda can't call an effectful function (KI-029); only `Int` and `String` are
  ordered and only scalars compared (KI-157, KI-162); functions come before their
  callers (KI-117); a recursive call's arguments are variables (KI-155); no
  Floats, whose printed form differs between the backends. Each can return when
  its KI is fixed.
- **Layout:** one statement per line, so the reducer (§7) can work line by line.
- **Effects, type classes and async were out of scope for S8.** Generating handlers
  needs effect-row typing, and async needs deterministic scheduling across
  backends. S17 adds them, with generics, records and modules (below).
- **`cargo xtask fuzz [--seed S] [--count N] [--ways W] [--jobs J] [--gen-only]`:**
  - It writes `<store>/fuzz_<seed>/cases/case_<i>.flx` (the store is verify's
    output folder, `.verify/`), recreated on each run. `--gen-only` stops there.
  - It compiles each case with `flux --dump-core` first, on all cores but two,
    and moves the ones that fail out of `cases/`:
    - to `internal/` when the compiler failed on its own: a panic, a failed Core
      lint or Aether check, a timeout, or a non-zero exit with no diagnostic.
      Each is a compiler bug. E999 counts by its title, since FBIP's E999 is an
      ordinary diagnostic.
    - to `genfail/` when it reported a diagnostic. Each is a generator bug.
    Both are counted on their own line, the target is zero, and either fails
    the run.
  - It runs `flux parity-check` on `cases/` and copies mismatching cases to
    `mismatch/`. The copies sit outside `cases/` because parity-check sweeps a
    folder recursively. `parity()` moved from `verify.rs` to `xtask/src/parity.rs`,
    shared by verify, sanitize, census, rewrite and fuzz.
  - `parity.log` and `summary.txt` sit beside them.
  - Defaults are `--jobs 1` and `--count 50`. Native builds are expensive, and one
    heavy run at a time keeps the machine usable.
  - Not done in S8: running `bisect-opt` on each opt-only mismatch (§13) and
    `--verify-each` on every case (§14, which S14 adds).

**What S8 found.** The first 200 programs of seed 1 found two bugs no fixture
had. Eight failed with E999: an unused `let` released a parameter its branch
returned without counting it, and with the parameter borrowed the same plan
passed the verifier and printed freed memory (KI-172, fixed before going on).
Case 61 is a native miscompile: a call whose result nothing reads, before a join
whose value comes from elsewhere, was made a tail call, so the function returned
the callee's result (KI-173). A planted miscompile, the `--optimize` AST
fold of `+` off by one when the left operand is 2 mod 5, made 47 of the 200
mismatch, all on the opt ways only. That run took 9:51 with `--jobs 4`.

**The clean runs.** Without the plant, seed 1 gave 46 mismatches and seed 2 gave
58. Most were one new bug, KI-174: every multi-statement block the AST fold made
from an `if true` had the same expression id, so the second inference under
`--optimize` typed one block with another's type and rejected valid programs
(43 and 51 cases). It hid the rest on the opt ways: KI-116, the VM moving a
variable out in a `do` block that the function read again, which the fold now
reached from ordinary code (12 and 7 cases), and KI-173. All three were fixed
test-first, and seeds 1 and 2 then agreed on all four ways, 200 of 200 each, in
about 2 minutes a run: most of the 9:51 had gone to diagnosing mismatches.

**S17: whole programs.** S8's programs cover scalars, lists, options, pairs,
positional `data`, pure helpers and `main`. S17 extends the generator in four
parts, each designed around its open KIs, as S8 was, and each turned on with its
own flag so that a seed's programs don't change when a part is added, and a bug
in one part doesn't flood the others:

- **S17a, generics and type classes.** Type parameters on helpers and `data`; a
  class with one or two methods, instances for the generated data types,
  `deriving` where it applies, helpers with a constraint (`<a: Show>`) called at
  more than one type. Around: KI-162 (no tuple, Array, Either or `Ord` container
  meets a constraint), KI-104 (no instance method calls itself, since parity runs
  `--no-cache`), KI-076 and KI-086 (no class inside a `module` block).

  As built (`cargo xtask fuzz --with classes`, cases in
  `.verify/fuzz_<seed>_classes/`):
  - **Types:** the data types may derive `Eq`, `Show` or both, and one generic
    `data G<a>` holds `a` or scalars.
  - **Classes:** one or two user classes of one to three methods `(x: a) -> R`,
    or `(x: a, y: a) -> Bool`. Sometimes two methods share a type, so swapped
    dictionary slots would still type-check, and sometimes one has a default
    body.
  - **Instances:** for some of Int, Bool, String and the data types. Their
    methods call no class method (KI-104), and sometimes a contextual
    `instance C<a> => C<G<a>>` calls the class's methods on an `a` field.
  - **Helpers:** half are generic `fn f<a>` or constrained `fn f<a: C>`, fully
    annotated (KI-101). A constrained one always ends in a call of one of its
    class's methods on its `a` parameter, so its dictionary is used.
  - **Expressions:** they also call class methods at any type with an instance,
    `==` on data deriving `Eq`, and `show` on data deriving `Show`.
  - **Unchanged without the flag:** a test pins the hash of seed 1's first 50
    programs.

  Left out: multi-parameter classes (KI-075, KI-073), superclasses,
  instances of prelude classes for user types, and higher kinds.

  **What S17a found** before parity ran, compiling seed 1's first 200 programs:
  - **KI-176:** an uppercase type parameter (`data G<T> … deriving (Eq)`, or
    `instance C<T> => C<G<T>>`) gives E444 where `a` works, so the generator
    writes `a`.
  - **KI-177:** `m(C10)`, a method on a generic type's nullary constructor,
    stops the compiler with E000 rather than E476, so the generator calls
    methods on the generic type only through an annotated variable.
  - **KI-175:** 104 of the 200 still stop with E000. A class method in an
    `if` or `match` that is an annotated `let`'s value is "answered with more
    than one dictionary". Even the prelude's `show` does it, and the fuzz run
    moves those cases to `internal/`. Fixed. The annotated `let` checked its
    value and then inferred it, and both passes raised the value's
    predicates. A constrained function called there compiled, and natively
    printed the wrong value, because it was passed an extra dictionary. The
    check pass now drops what it raised.
  - **Parity** after that, on the 96 that compiled: all agree on all four
    ways. With KI-175 fixed, all 200 compile and agree.
  - **The reducer:** for an internal error it compared only the first error
    line, which is the same for every E000, so a reduction could drift from
    one internal error to another. `judge` now includes the explanation
    line, with its positions masked.
  - **KI-178:** on the VM, a class method named like a prelude function
    (`first`) panics with "No instance of …" when `main` calls it. Natively,
    or from any other function, it works. The generator names methods `m<n>`,
    so it can't produce this; a probe written for the exit plant did.
  - **KI-179:** without `--strict`, `[]` is accepted at any type
    (`fn f(...) -> Bool { [] }`). The VM catches it at run time with E1004,
    and natively nothing checks it. The reducer found it by drifting from
    the plant, which is how the exit-status rule below came about.

  **The exit test, met** on seed 1, 200 programs, all four ways:
  - **Where the plant goes.** The first plant, in `emit_dict_globals`
    (`src/compiler/passes/codegen.rs`), changed nothing. That's the AST
    compiler's; the VM's CFG backend builds a dictionary from its Core
    definition like any other. A plant on the definition doesn't work
    natively either, because the simplifier inlines `__dict_*` into its
    caller, which then builds its own tuple. So the plant goes on the read:
    native lowering of a `TupleField` on a `__dict_*` variable swaps slots 0
    and 1 (`src/lir/lower.rs`, the `AetherExpr` arm, since native lowers
    Aether, not Core).
  - **Found:** 22 of 200 mismatch, every one with a constrained helper.
    Natively, 9 printed a different value, 10 stopped with a runtime error
    and 3 crashed. The VM ran all of them.
  - **Reduced:** `case_148`, 96 lines to 13, in 1:08; `case_2`, 60 lines to
    11, in 0:33. Both still call a method through a constrained helper.
    This took two reducer changes, both in §7. First, a mismatch keeps each
    way's exit status; before that, `case_2` and `case_64` slid to KI-179.
    Second, three passes: a class method with its instances' methods, an
    unused parameter with its arguments, and a one-line body joined to its
    `fn` line. Before them, `case_148` stopped at 24 lines.
- **S17b, records and closures as values.** Named-field `data` (0152), field
  access and update; lambdas bound, returned from helpers, stored in lists and
  data and called later; Arrays, Maps with `Int` or `String` keys (KI-157),
  `Either`. Still no Floats (KI-161 and the printed form).

  As built (`cargo xtask fuzz --with values`, cases in
  `.verify/fuzz_<seed>_values/`; `--with classes,values` combines both parts):
  - **Records:** one or two single-constructor named-field types `Rec<n>` of
    two or three fields (scalars, `Option<Int>`, at most one function). Built
    with the fields in any order, read with `v.f`, updated with
    `({ ...v, f: e })`, and matched with `Rec { f: p, ... }`.
  - **Closures:** function types of one or two scalars. A function value is an
    annotated lambda that may read anything in scope, a record's field, or a
    non-generic helper's name. Helpers take and return them, sometimes a
    helper's whole body is a lambda over its parameters, and lists and record
    fields hold them. A function variable is called with exactly its arity
    (KI-107).
  - **Arrays and Maps:** through `import Flow.Array as Array` and
    `import Flow.Map as Map` (KI-146): literals, `push`, `map`, `filter`,
    `reverse`, `from_list`, `fold`, `length`, `get` and indexing (as
    `Option`s, never `array_get`: KI-147); Map keys `Int` or `String` only
    (KI-157), `set`, `delete`, `merge`, `size`, `has`, `get` and indexing.
  - **Either:** `Left`/`Right`, a two-arm match, and `either` with two lambdas.
  - **Printing:** a value holding a function is never printed whole (a
    closure's printed form is the backend's own); `main` prints what it gives:
    the call for a function, `map` over a list of them, the other fields of a
    record. Never a Map's `keys` or `values`, whose order is the hash's.

  **What S17b found** before any program was generated, probing each form the
  generator would write on one program:
  - **KI-180:** a named-field constructor whose name has no lowercase letter
    (`R5`, `RGB`) can be declared but not built; the parser reads it as a
    constant. The generator names records `Rec<n>`.
  - **KI-181:** a record built anywhere inside an `if` condition or a `match`
    scrutinee doesn't parse, even inside parentheses or a call's arguments. The
    generator builds none there; a record in a condition comes from a
    variable.

  Then 200 programs of seed 1 (and 50 with `classes,values`) compile with no
  rejection, and the first 10 agree on `vm` and `llvm`. A record prints
  positionally (`Rec5(1, Some(2))`), as named fields are erased.

  **The exit plant:** native lowering swaps the first two captures when a
  lambda's closure is built (`src/lir/lower.rs`, the `AetherExpr::Lam` arm's
  `MakeClosure`), outside `Flow` so the prelude's own closures stay right. A
  lambda the simplifier inlines has no closure, so the plant shows through a
  closure that outlives its scope: one a helper returns (`121` natively against
  `112`), or one stored in a list.

  **The exit test, met** on seed 1, 200 programs, all four ways:
  - **Clean:** 200 of 200 compile and agree, before and after the generator
    change below.
  - **A gap the plant showed.** The first plant run caught 2 of 200. Of 118
    helpers returning a closure, 1 had a lambda reading two of its parameters,
    and none was ever called: every function type was drawn fresh, so nothing
    asked for a helper's result type. Now a returned closure combines two of
    the helper's parameters in an order that shows (`a - b`, `a + b` on
    Strings, `a && !b`), function types recur, and `main` binds and calls half
    the closures helpers return: 50 of 200 programs call one, against 0.
  - **Found:** 39 of 200 mismatch, the VM running all of them; natively about
    34 printed another value, 2 crashed, 2 stopped with a runtime error, and 1
    timed out.
  - **Reduced:** `case_130`, 103 lines to 7: a lambda in `main` capturing two
    Strings, called through a variable (`""` against `"bc"`).
  - **Drift, twice, onto real bugs.** The reductions of the second run
    (30, 41 and 43 lines, each to 4) all became `f()(…)`: `reduce` inlined
    `let v = f(); print(v(…))`, and natively a chained call gives back the
    closure (KI-183). One of the first run's printed a list of closures, which
    natively shows as `<unknown obj=0xf5>` (KI-182). Each way exited as before,
    so the exit-status rule couldn't tell; both bugs are filed.
- **S17c, effects and handlers.** One or two user effects; helpers that declare
  and perform them; `handle` with clauses that resume once or don't resume, in
  helpers and in `main`. Around: KI-029 (no `perform` inside a lambda), KI-102
  and KI-114 (no effect named after a builtin), KI-032 (wrappers annotated).
  Multi-shot handlers come after.

  As built (`cargo xtask fuzz --with effects`, cases in
  `.verify/fuzz_<seed>_effects/`; it combines with `classes` and `values`):
  - **Effects:** one or two `effect Eff<n> { op<n> : (P) -> R }` over
    scalars, `P` mostly `R`. One operation of one parameter each (KI-185,
    KI-184), and never a builtin's name (KI-114, KI-102).
  - **Effectful helpers:** `fn f(..) -> R with Eff1[, Eff2]`, which performs
    each effect of its row first and then may `perform` where a type fits, or
    call another helper whose row is within its own. A lambda never does
    either (KI-029).
  - **Handlers:** a `let` anywhere (in `main`, in a pure helper, in an
    effectful one) may be `g(args) handle Eff1 { clause }` for an effectful
    `g`, nested in `do { } handle Eff2 { }` when `g` has two effects: a call,
    bound to a `let` (KI-025), so every effect is handled before `main`.
  - **Clauses:** they resume once, give the handle's type without resuming,
    or one or the other on a condition. A clause resumes with its parameter
    and a variable in scope combined in an order that shows (`p - k`), so a
    clause that read the two swapped gives another value.
  - Left out: multi-shot resume, handlers with state, `Async` (KI-169,
    KI-144), and a clause that prints.

  **What S17c found** before any program ran, probing each form on one
  program and then compiling 200:
  - **KI-184 (High):** natively, an operation of two parameters gives its
    handle a closure: `lower_perform_aether` lowers only the first argument.
  - **KI-185 (High):** natively, every operation of an effect runs its
    handler's first clause: the handler is built from `handlers[0]` alone.
    The one parity fixture with a two-operation effect never reads the second
    one's result.
  - **KI-186 (Medium):** a clause that reads a value the handled call takes
    over stops the compiler with E999 (Aether, "read after it was released");
    1 of the 200 programs.
  - **The reducer:** on that case, `vm` and `vm_opt` printed different
    diagnostics, so `reduce` took it for a mismatch and shrank it to a
    program neither way could parse. When no way compiles a case, the
    compiler's own failure now comes first (test-first).

  Then 199 of 200 compile (the other is KI-186), 10 agree on `vm` and `llvm`,
  and 50 with all three parts compile.

  **The exit plant:** native lowering binds a clause's parameter and its first
  capture to each other's values (`lower_handler_clause_aether`, outside
  `Flow`). A capture the simplifier folds to a constant isn't one, so the plant
  shows through a clause that captures a parameter or a computed value
  (`9` against `-5`).

  **The exit test, met** on seed 1, 200 programs, all four ways:
  - **Clean:** 199 of 199 agree; the other is KI-186, and 0 generator
    failures.
  - **A gap the plant showed.** The first plant run caught 4 of 200. Of 80
    clauses, 13 resumed with both their parameter and a variable, most
    captures were constants the simplifier folds in, and the helper handled
    often never read what it was resumed with (`(v - v)`, or nothing). Now
    every effects program has a handler helper that `main` calls:
    `fn h(a: R, ..) -> R { let v: R = g(..) handle Eff { op(resume, p) ->
    resume(((p - a) + e)) }; v }`, around a helper `g` over the first effect
    (whose parameter is always its result's type) that gives what it
    performed combined with another value. Neither `e` reads the value it is
    combined with, which would cancel the swap (`((p - a) + (a + a))`). The
    call reads only `h`'s other parameters and the clause only `a`, so it
    keeps clear of KI-186; a first version that didn't hit it in 27 of 200.
  - **A generator bug the change showed:** with values on, an effectful
    helper could return a function type, and `-> (Int) -> R with E` gives the
    row to the function returned (E400 on its `perform`, E300 on a handle
    around it): 2 of 50 programs with all three parts. Effectful helpers no
    longer return one (test-first).
  - **Found:** 154 of 199 mismatch. Most of the rest are Bool effects whose
    parameter and capture happen to be equal. Each mismatch costs parity
    about 80 seconds against 3 for a pass, in its layer-by-layer diagnosis,
    so the run took 54 minutes against 2 clean.
  - **Reduced:** four of the first five to 8 to 13 lines, each a clause that
    gives its capture without resuming (`op(resume, p) -> a`), where the plant
    gives it the parameter: `""` against `"bc"`, `23` against `48`. The fifth
    drifted onto KI-182 (`print(\x -> 0)`), as in S17b.
- **S17d, async and modules.** Tasks whose results are awaited in a fixed order,
  and channels with one producer and one consumer, so the output doesn't depend
  on scheduling; a case can be a folder with a module file beside its `main`,
  which the reducer then has to shrink as a whole. Around: KI-108 and KI-169
  (native async; one `run_async` per program), KI-144, KI-103 (no constructor
  through a module alias), KI-110 and KI-146. KI-108 may have to be fixed first.

  **Probes first.** KI-108's five channel programs that aren't HTTP examples
  now print what the VM prints natively (two of them on 10 of 10 runs), so
  KI-108 wasn't in the way and stays open for its HTTP examples only. Every
  async and module form below ran the same on all four ways before the
  generator wrote it. S17d became two parts, independent of each other, the
  second changing the case layout for everything.

  As built, `async` (`cargo xtask fuzz --with async`, cases in
  `.verify/fuzz_<seed>_async/`):
  - **One helper per form,** each with `Async` in its row, never called from
    pure code and never handling a user effect: two of no parameters that
    `both` takes by name (KI-029 rules out effectful lambdas); one that spawns
    two tasks over its parameter and awaits them in order; one that fills a
    channel with two or three values, closes it and drains it in one fiber;
    and one where a local producer fills a channel while a local consumer
    drains it, under `both`. What they give is combined in an order that shows
    (`a - b`, `a + b` on Strings, `a && !b`).
  - **One body calls them all,** and `main` runs it with the program's only
    `run_async` (KI-169) and prints what it gives. Nothing else prints, so no
    fiber prints from another worker (KI-144). Calls go through the modules'
    aliases (`Async.both`, `Task.await`, `Channel.recv`), which check arity
    (KI-146).
  - Left out: anything timed (`sleep`, `timeout`, `race`, `select`),
    `yield_now`, worker counts, and a user effect in an async helper.

  As built, `modules` (`--with modules`; each case the folder
  `case_<i>/` holding `main.flx` and `M<n>.flx`):
  - **The module** holds the program's data types and records and one to
    three plain helpers, then a pair helper, `fn f(a: S, b: S) -> S`, combining
    its two parameters in an order that shows. Each item is `public`, and the
    module file repeats the program's imports.
  - **`main.flx`** imports it with `import M<n> as A<n>` and calls its
    functions through the alias, or in half the programs by their bare names
    too, exposed. Types and constructors come in only through `exposing`: a
    constructor through an alias fails natively (KI-103), and a qualified
    type can't be written (KI-023). `main` always calls the pair helper
    through the alias.
  - **Kept in `main`:** classes and instances (KI-086, KI-076), effects, and
    the generic, effect, handler, closure and async helpers. One module per
    case (KI-056), never named `Main`, `Flow` or `Flume`.
  - **The pipeline** takes a case's entry (`case_<i>.flx` or
    `case_<i>/main.flx`) and moves or copies a folder case whole.

  `cargo xtask fuzz --reruns N` (new) runs each case every way agrees on N
  more times on each way, a native way on a cache of the case's own; a case
  whose finish, exit or stdout changes goes to `varies/`.

  **What S17d found:**
  - **KI-187 (Medium), fixed:** a module file got none of the prelude's
    imports, which the driver gave the entry file only. Natively, each module
    compiled on its own, its calls of `map`, `fold`, `filter`, `sum`, `length`
    and `reverse` were undefined (E004); on the VM they resolved when the
    prelude happened to be compiled first, and `either` didn't. 7 of the
    first 10 modules cases, so it was fixed before the part's runs: the module
    graph gives each user module the prelude's imports it doesn't make itself
    (`build_with_prelude`), and `CACHE_EPOCH` is 143. Its verify run changed
    no output: Core dumps only reordered, the class methods' fallback loads
    one name more, and one call (`Flow.List.each`'s own, in `lib/Flume`) now
    borrows the list it used to `dup` and leak. `compiler_allocs` grew 1.1 to
    2.3 % on four examples that use modules.
  - **A generator bug, older than S17d:** with classes on, `match None {
    Some(p) -> m(p), .. }` gives `p` no type, so a class method called on it
    can't be resolved (E459), in 2 of 50 programs with all four parts; such a
    `match` now binds nothing its arms read.
  - **The reducer** drifted onto KI-145 and stopped at 19 lines on the async
    plant; see §7.

  **The exit tests, met** on seed 1, all four ways:
  - **`async`, clean:** 200 of 200 compile and agree, and with `--reruns 10`
    all 200 print the same on every run of every way.
  - **`async` plant:** native `buf_pop` (`runtime/c/channel.c`) gives the
    newest value when two or more are buffered: `227` against `196` on the
    probe, and 7 of the first 10 generated cases. After the reducer fixes, the
    first five reduce to 12 lines each: two sends, and natively the first
    receive gets the second value.
  - **`modules`, clean:** after KI-187, 200 of 200 compile and agree, and all
    200 print the same on 10 reruns of every way.
  - **`modules` plant:** native `lower_call_expr_aether` swaps the first two
    arguments of a direct call to a user module's function (`flux_M<n>_*`):
    42 of 50 found. The first five reduce to 9 lines over the two files each:
    a module function giving its first parameter, called through the alias,
    natively given the second (`"bc"` against `""`).

### §7 The reducer

- **`cargo xtask fuzz reduce <case.flx | case folder> [--ways W] [--jobs J] [--timeout S]`:**
  delta debugging (ddmin) over lines, after the passes below. A candidate
  deletes a set of lines; a deletion that splits a brace pair is widened to the
  lines the pair encloses. Code: `xtask/src/fuzz/reduce.rs`.
- **Folder cases (S17d).** A case is its files, `main.flx` first: one file, or
  a folder (named by itself or its `main.flx`) holding `main.flx` and the module
  beside it. Every candidate is written as a folder, so the module resolves.
  Each file is reduced with the others held fixed, until a round changes none.
  Before each round, the module is put into `main`: its imports `main` lacks,
  then its items, no longer `public`, before `main`'s own, with `main`'s
  imports of it gone and calls through the alias by their bare names. A bug
  that survives that isn't about modules, and its case goes on as one file.
- **Keeping a candidate:** the pair of ways that disagreed on the original
  must still differ on the same stream (exit, stdout or stderr), each way must
  exit as it did on the original, and each way must compile it exactly when it
  compiled the original. Without the exits, a case where native fails and the
  VM runs slid to one where the VM fails and native runs (S17a's plant
  reduced to KI-179). The pair is the one
  with the fewest native ways among those that disagree, so a bug the VM shows
  is reduced on the VM alone. The two ways run directly, not through
  `parity-check`, which would run every way per candidate; a native pair
  checks `--dump-core` first. A case every way agrees on but the compiler
  fails on itself (one in fuzz's `internal/`) is reduced while it fails with
  the same first error line.
- **Syntax-aware passes first.** Line ddmin spends most of its runs on
  candidates that do not parse. Before it, the reducer tries edits that keep
  the program well formed, as Perses and llvm-reduce do:
  - delete a whole top-level item;
  - delete a class method together with its method in every instance of the
    class, a contextual one included;
  - delete a parameter a top-level function never reads, together with the
    argument in its place at every call (none when the function is passed as
    a value);
  - delete a statement, or a `match` arm when a later arm is a wildcard;
  - replace an `if` with one of its branches, or a `match` with one arm's
    value; a `match` with one arm whose pattern names the scrutinee or its
    tuple's parts gets the parts put in for the names;
  - replace a `let`'s value with a literal of its declared type (`0`, `false`,
    `""`, `[]`, `None`, tuples of these), the type taken from the annotation the
    generator writes;
  - inline a `let` used once;
  - replace an expression (a bracketed group, a call or a string) with a
    literal, one of its operands, a call's argument, or a tuple's or list's
    element, largest first. Its type is not known, so a wrong one is turned
    away by the compile check;
  - drop a `#{..}` piece from a string (S17d).

  Line ddmin runs after the deleting passes and before the expressions pass,
  which tries the most candidates per line and should see the smallest
  program. Last in each round, a function or instance method whose body is
  one value is written on one line (`fn m(x) { "" }`). It doesn't make the
  program smaller, but it makes the line count measure the program rather
  than the generator's layout, which gives every body three lines. A block
whose lines are each one arm, a `match`'s mostly, goes on one line the same
way, so `inline` can then fold the `let` it's bound to (S17d). Rounds
  repeat until one changes nothing. A pass that keeps a
  candidate goes on from there rather than starting over, which would retest
  every candidate before it.
- **Cost:** candidates are tested `--jobs` at a time (default 4) and each
  distinct text once. Native candidates build the standard library into a
  cache per job slot instead of on every run (about 0.8 s down to 0.3 s). A
  candidate a native way keeps is run again without the cache before it's
  kept: an object cached for one candidate can keep another program's
  constructor tags (KI-145) and show a difference the candidate doesn't have,
  which two of S17d's first five plant reductions drifted onto. The result is
  checked again with `--no-cache` too. `--timeout` defaults to 10 s:
  a candidate can recurse forever, and a timeout kills what flux started as
  well as flux, since the built program would otherwise hold the output pipes
  open.
- **Output:** `<case>.min.flx` beside the case, or the folder `<case>.min/`
  when the module is still needed, and the run's candidates in
  `.verify/reduce_<case>/`.
- **Promotion:** a minimized case goes to `tests/parity/` with `// expect: success`
  and a `parity-expected-stdout` block taken from the way that is right. It goes in
  the commit that fixes the bug, or with a `// skip-way:` and a KI if the bug stays
  open.

**What S9 measured.** On seed 1's mismatches: the planted fold's case_106, 69
lines to 3 (`print((67 + 10))`) in 170 runs and 0:25 on `vm` vs `vm_opt`;
KI-173's case_61, 61 lines to 11 in 282 runs and 0:59 on `vm` vs `llvm`; and
case_6, 42 lines to 14 in 129 runs and 0:08. case_6 was not the plant: on the
clean compiler `--optimize` rejects it with E300, typing a `let` of a data type
as `String`, where `vm` runs it. A planted run can hide real opt bugs among its
mismatches, so a fuzz run is judged on the clean compiler.

### §8 Checked skips

A `// skip-way:` hides a way until someone removes it, even after its bug is
fixed. Two checks keep skips honest:

- **Unexpected passes.** `parity-check --check-skips` runs the skipped ways as
  well, but outside the verdict. When a skipped way agrees with the others (and
  with the expected output, when there is one), it prints
  `UNEXPECTED_PASS <file> <way>: KI-102 may be fixed`, and the summary counts
  `UnexpectedPass: n`. verify passes the flag and records a note, not a failure:
  the fix may be on another branch. This is lit's `XPASS` and pytest's
  `xfail(strict=True)`, reported rather than failed.
- **Open KIs only.** Every KI a `// skip:` or `// skip-way:` reason names must
  be listed under `## Open` in `docs/known_issues.md`. One under `## Resolved`,
  one whose heading says FIXED, or one missing from the file is a metadata
  error, like a `skip-way:` reason without `KI-` (§2). A `skip:` that names no
  KI is not checked. After S5, 12 remain: 9 companion files for compiler
  diagnostics, one that prints the clock, and two TCP fixtures that time out
  intermittently. The 13th described a VM/native divergence and is now a
  `skip-way:` citing KI-114. `parity-check` reads the file given as
  `--known-issues <path>`, so a plain run without it behaves as before.

### §9 Better dump comparison

- **Normalized hashes.** Next to the exact hash, `hashes.tsv` gains a hash of
  the dump with every compiler-chosen number replaced by `_`
  (`DumpHash::normalized`, `sweep::normalize`). These are the digits after `#`,
  `%`, `%t` or `<sym:`, and after `v`, `b`, `bb` or `fn` when that prefix starts a word,
  which covers the cfg, core, aether and lir dumps. Literals and identifiers
  such as `sub2` keep their digits. `compare --content` then reports each
  changed file as one of:
  - `structure`: both hashes changed, so the program differs;
  - `numbering`: only the exact hash changed, so the same program is numbered or
    ordered differently.

  `--cmp` fails on either. `--cmp=structure` fails only on `structure`, for a
  change that renumbers on purpose. S4's 900 files would all have read
  `numbering`, which points at iteration order at once.
- **Determinism in verify.** After each sweep, verify reruns a sample of its
  files (`--det-sample`, 50 by default: every file whose name hashes into the
  sample, so the sample is the same on every run) with the same compiler and
  compares the exact hashes. A difference fails the step and names the file.
  It costs about two seconds per mode.
- **More stages swept.** An `aether` mode (`--dump-aether`), where ownership and
  reuse decisions show, and a `lir` mode (`--dump-lir`). Each costs about what
  `core` does; §13 records the measured cost. LLVM IR stays a future
  possibility, since it needs the native toolchain.
- **Shuffled internal order.** A hidden `--shuffle-seed <n>` flag (in
  `FLUX_SHUFFLE_SEED` too) changes, by seed, the order in which passes visit
  the program's definitions, an order that should not matter
  (`src/shared/shuffle.rs`, `visit_order`). Go's `ssa/check/seed` does the
  same for its SSA passes.
  - **Where:** the Core simplification round and the normalization loop
    (`src/core/passes/mod.rs`), and Aether planning (`src/aether/mod.rs`).
    Each result goes back in its own place, so the program keeps its order and
    only the numbers handed out can change. CFG and LIR lowering are left
    alone: there, the order a definition is lowered in is its place in the
    output, so a shuffle would change the dump on every run.
  - **Map iteration is not shuffled.** std's `HashMap` and `HashSet` already
    change their order from one process to the next, which is how S4 and S6
    found their bugs. A map whose order reaches output must be sorted, not
    shuffled. `ordered` (sorted normally, permuted under a seed) is there for
    a loop whose order should not matter, and nothing uses it yet.
  - **Comparing.** Another visit order may renumber but must build the same
    program, so a shuffled run is judged by the normalized hash: `numbering`
    passes and `structure` fails. `sweep --determinism --shuffle` runs the
    second sweep under seed 1, or `--shuffle-seed <n>`. After its plain rerun,
    verify's determinism sample reruns the same files under a seed taken from
    the run's tag (`determinism <mode> shuffled (seed n)`), so a failure
    replays with that seed.
  - **Off where order must hold:** under `--opt-bisect-limit`, which numbers
    rewrites in definition order; and a seeded build uses no module cache.
- **Bytecode cache determinism.** `vm_cached` runs read the cache written by an
  earlier run. `sweep --determinism --mode cache` runs each program twice, each
  time with an empty `--cache-dir` and `FLUX_HOME` at the same path, and
  compares the files written, byte for byte.
  - **It has to run the programs:** any `--dump-*` flag turns the VM cache off,
    and `check` writes none.
  - **Its corpus is `tests/parity`**, whose programs are meant to run, quickly
    and without the network. It is not part of verify.

**What S6 found** (2026-10-17).

- **LIR closures captured their variables in `HashSet` order.** The sets came
  from `collect_free_vars` and the Aether `collect_free_vars_aether`. So two
  native builds of one program differed, although each was correct. The sets
  are now `BTreeSet`s. The `lir` sweep showed this as `numbering` on its first
  three files.
- **The bytecode cache differed between runs:** 126 cache files, from three
  programs. Four causes were fixed:
  - interface maps were serialized in hash order;
  - a loaded interface interned its new names in hash order;
  - effect lists in runtime contracts and effect rows were in hash order;
  - an interface's members were defined as globals in hash order.

  Six instance-heavy programs still differ, and are filed as KI-115.

**Measured cost** (verify s6, the whole corpus):

| step | time |
|---|---|
| `aether` sweep | 0:21 |
| `lir` sweep | 0:21 |
| `core` sweep, for comparison | 0:20 |
| each determinism sample | 1–3 s |

Together they add about 45 s to a run. The cache check, which verify does not
run, takes about 70 s over `tests/parity`.

**What the shuffle found** (2026-11-21, seed 1, 1,664 files per mode). No
definition order changed a program. `cfg`, `core` and `core-opt` were
unchanged. The readable Core dump numbers temporaries as they appear, so the
renumbering under the seed does not show there; with `--dump-core=debug` it
does, normalized away. `aether` renumbered 1,031 files, all `numbering`. A
planted dependence, not committed, was caught on 4 of 25 files as
`structure`: Aether left the first definition it visited unplanned. Each
shuffled sweep costs what a plain one does (cfg 0:40, core 0:24, core-opt
0:34, aether 0:29). Verify's shuffled sample adds 1 to 3 s per mode.

### §10 Semantics-preserving rewrites

Every fixture with expected output, or that passes parity, is already a test
with a known answer. A rewrite that cannot change the meaning of a program must
not change that answer. This is metamorphic testing, as EMI (Equivalence Modulo
Inputs) does for C compilers.

- **`cargo xtask rewrite [--kind K|all] [--seed S] [--ways W] [<dir|file>…]`**
  writes rewritten copies of each fixture to
  `.verify/rewrite_<seed>/<kind>/<path>` and runs `parity-check` on each kind's
  folder. The defaults are every kind, seed 1, the ways
  `vm,vm_opt,llvm,llvm_opt`, and `tests/parity` and `examples/guide`. It is a
  text transform over the fixture's tokens and top-level items, std-only, in
  `xtask/src/rewrite/`, with its own small tokenizer (strings with `#{…}`,
  nested comments). Each file's choices come from the seed and its path, so a
  run can be repeated exactly.
- **Each copy is checked against the original's output.** A fixture with an
  expected-stdout block keeps it. For one without, the original is run once on
  the VM and what it prints is written into the copy's header, so the copy is
  checked against it and not only for agreement between its ways.
- **Kinds,** in order of value:
  1. `reorder`: shuffle the top-level `fn`, `data`, `type`, `effect`, `alias`,
     `class` and `instance` items, each within the run between two pinned
     items. Imports and top-level `let`s are pinned: a `let` runs where it is
     written, and whether a function may read a `let` written below it is a
     language rule, not something a rewrite should decide. Comments before an
     item move with it. This targets any lowering or inference that depends on
     definition order.
  2. `rename`: give each parameter, `let` binder and lambda parameter of a
     function, class or instance a fresh name (`rw<k>_<name>`), at every use in
     that item and inside `#{…}`, but not after `.`. Names that could be
     something else are left alone: anything the file declares, any field
     (a name before `:` in braces, or a punned one), and a name used in the
     item before it is bound. This catches name capture and lookups by name
     that should be by binder.
  3. `let-wrap`: replace a call's argument `a` with `do { let rw<k> = a; rw<k> }`,
     at most eight per file. Evaluation order and effects stay the same; the
     shape changes, which exercises the optimizer's inliner and the ownership
     pass. Patterns, handler-arm heads, definitions, lambdas (which take their
     parameter types from the call) and calls inside interpolations are left
     alone.
- **What is skipped,** and counted by reason in `summary.txt`: files without
  `fn main`, files that declare a `module` or import anything outside `Flow`,
  `skip:` and `stdout: varies` fixtures, `expect: compile_error` fixtures,
  files under a folder with a `parity.dir` (its defaults would not travel with
  the copy), and files the splitter cannot read.
- **A copy that no longer compiles** is counted on its own line, with a target
  of zero, and set aside (`*.flx.no-compile`) so parity does not count it again.
  It is either a rewriter bug or a compiler that depends on what was rewritten,
  and is triaged as one or the other. `failures.txt` lists every failure.
- verify does not run it. It is a command for refactors of lowering and for a
  weekly run, like `fuzz`.

**What the first run found** (seed 1, `--ways vm`, 0:25 for `reorder` alone, 1:29
for all three kinds). 190 of the 195 fixtures could be rewritten. `rename`
found nothing in its 162 copies. Two bugs and one rewriter bug:

- **[KI-116](../../known_issues_resolved.md#ki-116)**, from `let-wrap`. On the VM, a
  variable read by `let t = x` inside a `do` block is uninitialised afterwards.
  47 of the 190 copies fail, some with wrong output and no error.
- **[KI-117](../../known_issues_resolved.md#ki-117)**, from `reorder`. A function written
  after its caller is typed from the call, giving a spurious `E400` in one copy
  and the VM's closure check ([KI-111](../../known_issues_resolved.md#ki-111)) in two.
- **A rewriter bug:** `let (x, y) = …` was taken for a call to `let` and
  wrapped. The fix came with its test.

**The full run** (seed 1, `vm,vm_opt,llvm,llvm_opt`, 198 fixtures, 1:34:32:
`reorder` 8:50, `rename` 9:16, `let-wrap` 1:16:14) found nothing new.
`rename`: 164 copies, 0 failures. `reorder`: 1 copy that no longer compiles and
2 `MISMATCH`, all KI-117. `let-wrap`: 51 `MISMATCH`, all with the VM ways
against the native ones, which agree: KI-116. Parity takes most of the time, so
a quick check is `--ways vm`, about 1:30 for all three kinds. `rewrite` runs
parity without `--check-skips`, since a rewritten copy that passes (reorder
can undo a KI fixture's order) says nothing about the KI.

**The exit check.** A planted order bug, predeclaration skipping every
function written after `main`, made 78 reordered copies stop compiling
(`E004`), against 1 without it (KI-117), in 0:32 with `--ways vm`.

### §11 Behaviour against the base compiler

`--cmp` (§4) fails on any dump change, but most refactors change dumps on
purpose. What they must not change is behaviour.

- **The `behaviour` check** (built 2026-11-22) runs every fixture once more on
  the `vm` way, with the compiler the base run's cfg sweep kept
  (`.verify/<base>/sweep_cfg/flux`), and compares it with this compiler's
  `vm` run:
  - It compares stdout and exit kind, not stderr, since a change may reword
    a diagnostic on purpose.
  - A difference fails the step and names the file, with the first lines
    that differ.
  - It runs in every verify with `--base`, as `metrics` does. `--skip
    behaviour` leaves it out, and naming it without `--base` is an error.
    The plan was a `--behaviour` flag, but at 0:18 for 394 fixtures it costs
    too little to be opt-in.
  - A base run without sweeps kept no compiler, and the step fails saying so.
- **How:** `parity-check --behaviour-of <compiler>` runs the base compiler
  after the ways, through parity's own handling. A `// skip-way:` of `vm`
  skips it too, `// stdout: varies` compares exits only, and timeouts and
  normalized stdout are parity's. It covers main parity's four directories,
  `examples/guide` and `tests/programs/aether`, with the log in
  `<run>/behaviour.txt`.
- **No expected output needed.** So it covers every fixture, including the
  ones that only check that the backends agree, and it catches a change that
  breaks both backends the same way, which parity cannot see. When both
  compilers are wrong in the same way it shows nothing, which parity
  already accepts.
- **The library is shared.** Both compilers read this checkout's
  `lib/Flow`, since a compiler finds it by walking up from the entry file.
  So a change to the library itself is not compared, and a base compiler
  that cannot compile the head's library fails every file.
- **The exit check (2026-11-22, base `s14`):**
  - On the unchanged branch, 394 fixtures and 0 differ.
  - A planted parser change, `42` parsed as `43`, not committed, makes both
    backends print 43, and the check fails on 46 files, each with its first
    line (`-42` / `+43`).
  - Main parity caught 27 of them, through the fixtures' expected output.
    Of the other 19, seven have no expected output (six in
    `tests/programs/type_classes`, one in `tests/flux`), and twelve are in
    directories main parity does not run (ten in the guide, two in
    `tests/programs/aether`).

### §12 Run time

verify took about 22 minutes when this was written; main parity was 15 of
them, and `parity-check` ran one fixture at a time. With S11 built, a full run
took 13:57 (2026-11-21, `s6shuffle`): the suite 6:01, the five sweeps with
their determinism checks about 2:30, main parity 3:13, heap parity 1:24 and
the two debug parities 0:26. The suite is now the largest step.

- **Parallel fixtures** (built in S16, which needed them first).
  `parity-check --jobs N` runs N fixtures at once, each with its own ways in
  sequence, and prints verdicts in fixture order. verify passes `--jobs` to the
  sweeps and to every parity step. The default was meant to be 2, since native
  builds are heavy, but the cores − 2 the sweeps already used turned out to fit
  (2026-11-11), and `--jobs` overrides it.
- **Opt ways when they matter.** *Dropped (2026-11-22).* The plan was to run
  `vm_opt` and `llvm_opt` only when the diff against the base touched the
  optimizer (`src/core/passes/`, `src/aether/`), under `--opt`, or with no
  base. Two things changed:
  - With `--jobs`, the whole main parity step takes about 3 minutes, so
    skipping the opt ways would save under one.
  - The opt-only bugs S8 found were outside that list. KI-174 was an id clash
    in the AST fold that type inference then tripped on, and KI-116 a move in
    the VM's bytecode compiler (`src/compiler/`) that only the fold's output
    reached in ordinary code. Neither touched `src/core/passes/` or
    `src/aether/`.

  The opt ways stay in every run, which settles §3's "for now".
- **Per-fixture counts, not times.** Wall time is noisy, which is why
  rustc-perf compares instruction counts and GHC keeps per-test metrics with
  acceptance windows. A hidden `--metrics <file>` flag makes `flux` write
  numbers that are the same on every run of the same compiler:
  - over the program's own functions: `core_size` after optimization, and
    Aether's `aether_allocs`, `aether_dups`, `aether_drops` and
    `aether_reuses`;
  - `bytecode_bytes`, the instructions compiled from the entry file;
  - `vm_instructions`, the instructions the VM dispatched, and `vm_allocs`,
    the allocations during the run, from a counting global allocator that only
    the `flux` binary installs (`src/alloc_count.rs`);
  - `compiler_allocs`, the allocations before the program runs.

  A program that starts worker VMs records no run counts, since which VM runs
  which task depends on scheduling.

  `parity-check --metrics` collects them per fixture on the `vm` and `vm_opt`
  ways. verify keeps them in `<run>/metrics.tsv` and, with `--base`, compares
  them in a `metrics` step (`xtask/src/metrics.rs`):
  - a count is worse when it moves past its metric's tolerance in its bad
    direction: every count is exact except `vm_allocs` and
    `compiler_allocs`, which may move by 1%, and `aether_reuses` is worse when
    it drops, not when it grows;
  - a count only one side has, from a new fixture, is counted but not judged;
  - every changed count is listed in `<run>/metrics_diff.txt`;
  - a worse count fails the step unless the run passes `--accept-metrics`,
    which lists them as accepted instead;
  - a base run from before S11 has no counts, and the step says so and passes.

  Wall time stays in the summary as a coarse signal.
- **A quick tier.** `verify --quick` runs fmt, clippy, the build, the three
  sweeps with determinism sampling, and main parity over `tests/parity` only.
  It is the check while working; the full verify is the check before a merge.
- **Choosing checks (2026-11-02).** `--only <checks>` runs just the checks it
  names and `--skip <checks>` all but those. The names are `fmt`, `clippy`,
  `suite`, `sweeps`, `parity`, `metrics`, `debug-build-parity`, `debug-parity`
  and `heap-parity`. `--skip-suite` and `--skip-sweeps` stay as
  `--skip suite` and `--skip sweeps`.
  - **Refused:** a check that needs another (`metrics` without `parity` or
    `--base`), and a flag that needs a check (`--cmp` without `sweeps`,
    `--accept-metrics` without `metrics`).
  - **A partial run says so:** each check it left out is a `skipped` line in
    `summary.txt`, and the run ends with "partial run: … a merge needs the
    full verify". Its total is not compared with a base's.
  - **Quick tier:** this replaces the quick-tier flag, since a preset over
    these names gives the same thing if one is ever wanted.

**The S11 exit check (2026-11-22).** These were `--only parity,metrics` runs
on main at 85b56b0f, 13 jobs by default, each after a build.
- **Jobs:**
  - main parity took 2:44 with the default and 15:00 with `--jobs 1`, about
    5½ times faster;
  - both gave the same 332 verdicts, 0 MISMATCH.
- **Planted allocation:** one extra `Box` per 16 VM instructions, in
  `src/vm/dispatch.rs`, not committed.
  - Parity stayed clean.
  - The `metrics` step against the unplanted run failed with 528 counts worse,
    all `vm_allocs` on `vm` and `vm_opt`, for example
    `ki_098_baseline_one_instantiation.flx` 2834 → 2945 (+3.9%).
  - With `--accept-metrics` it passed, listing them.
- **Not clean:** the unplanted run itself failed `metrics` against s6shuffle
  on one count, `async_select_loser_watchers_reclaimed.flx`'s `vm_opt`
  `vm_instructions`, 33493 → 33543. That count depends on scheduling, and so
  does whether a task-spawning fixture writes run counts at all. Filed as
  KI-212; until it is fixed, a metrics failure only on async fixtures' run
  counts is that issue.

### §13 Optimization bisection

An opt-way mismatch (§3) says the optimizer broke a program, not which of its
rewrites did. LLVM's `-opt-bisect-limit` answers that by numbering rewrites.

- **A rewrite counter.** `--opt-bisect-limit <n>` (hidden; also
  `FLUX_OPT_BISECT`; `src/shared/opt_bisect.rs`) numbers every optimizing
  rewrite as it is about to fire, and skips those numbered above `n`, so `0`
  runs none of them. Each fire site asks `opt_bisect::allow(pass, what)` and,
  when told no, keeps the term as it was. What is counted:
  - Core simplification (`src/core/passes/`): beta, case-of-case,
    case-of-known-constructor, known-shape specialization, algebraic
    identities, constant folding, both let inliners, dead `let`;
  - the AST rewrites `--optimize` adds: desugaring, constant folding, and the
    type-informed fold's dead branches, constant propagation and inlining;
  - Aether: drop specialization (with the reuse on its unique path, which has
    no drop left to fall back on), dup/drop fusion, reuse, and selective field
    writes.

  Not counted, since a program is wrong without them or they are shared
  across modules: builtin promotion, canonicalization, ANF, dictionary and
  evidence passes, dup/drop insertion and borrow inference.
- **The same numbers on every run.** The counter is process-wide, and with a
  limit set the process builds rayon's pool with one thread, so modules
  compile, and rewrites are numbered, in one order. Native compiles a module
  more than once; each compile numbers its own rewrites, in order. Without a
  limit, `allow` is one read and always says yes, so ordinary builds are
  unchanged.
- **`--opt-bisect-limit -1`** runs everything and prints one line per rewrite to
  stderr: `opt-bisect: 49 constant_fold: fold IAdd in main (<module>)`. An AST
  rewrite names only its module, since it comes before Core.
  `FLUX_OPT_BISECT_SHOW=<def>` prints that definition's Core after the Core
  passes and its Aether after Aether.
- **`cargo xtask bisect-opt <fixture> [--way vm_opt|llvm_opt]`** runs the plain
  way as the reference, then the opt way with `-1` twice. Two different lists
  of rewrites stop it as non-deterministic. If the full opt run already
  behaves like the plain one, there is nothing to bisect. If the run with
  limit 0 still differs, the cause is outside the counted rewrites: the
  simplifier's extra rounds, LLVM's own `-O2` under `llvm_opt`, or an
  uncounted pass. Otherwise it binary-searches for the smallest limit whose
  run differs, about log2(r) runs, and reports that rewrite's line and a
  diff of its definition with the limit one below and at it. The report is
  in `.verify/bisect_<name>/report.txt`. "Behaves the same" is the same exit
  code, the same stdout, and the same stderr when the run failed.
- **Where it fits.** CONVENTION.md's debugging guide gains it as the first step
  for an opt-mode mismatch, and the fuzz driver (§6) runs it on each mismatch
  under `--optimize`.

**What S13 found.** Optimizing rewrites are rare in the fixtures' own code:
`stdlib_pipelines.flx` has 119 with `--optimize` on the VM, nearly all in
`Flow`. Across `tests/parity`, the 20 most frequent kinds add up to about 190
rewrites in the fixtures' own code; the inliners and the AST constant fold
lead, and Core constant folding fires there 7 times.
The exit check planted a wrong `IAdd` fold, active only under `--optimize`.
`parity-check tests/parity --ways vm,vm_opt` reported no mismatch, which led to
[KI-118](../../known_issues.md#ki-118): on the VM, `main`'s own body does not go
through the Core simplifier, and the fixture that should have caught the plant
has all its code in `main`. With the same code in a function
(`tests/parity/core_inline_outside_main.flx`), `bisect-opt` named the planted
rewrite in 11 runs: `opt-bisect: 50 constant_fold: fold IAdd in f`, the diff
showing `IAdd(41, 1)` become `43`, on `vm_opt` in about a second. On `llvm_opt`
it named rewrite 150, the same fold in the last of native's compiles of `f`.

### §14 IR checks after every pass

Flux already checks its IRs at a few points:

- Core lint (`src/core/passes/lint.rs`, modelled on GHC's `-dcore-lint`) runs
  after every simplification round and after normalization, and is fatal
  (`E998`). It checks structure: scope, duplicate binders, parameter-type
  arity, empty `case` and `letrec`. It does not check types.
- `verify_contract` (`src/aether/verify.rs`) checks Aether's drops, reuse tokens
  and field masks.
- `validate_ir` (`src/cfg/validate.rs`) checks CFG IR.
- LIR has no verifier.

rustc's `-Zvalidate-mir`, Swift's `-sil-verify-all` and Scala's `-Ycheck:all`
run their checker after *every* pass, so a broken pass is named where it breaks
the IR rather than seen later as wrong output.

- **`lir::verify`** (`src/lir/verify.rs`, built 2026-11-22). LIR has no
  types and keeps its terminator in a field of its own, so "one terminator per
  block" holds by construction. The rules, each a `Rule` an error names:
  - `blocks`: a function has blocks, and `blocks[i].id` is `i`, which the
    emitter indexes by;
  - `target`: every branch, call continuation and match arm names a block
    that exists;
  - `callee` and `arity`: a direct call, a direct closure call and a closure
    name a function the program has, and pass the parameters and captures it
    takes (the emitter panicked on an unknown one);
  - `redefined`: a variable is defined once. A block parameter is the
    exception: each predecessor writes it with a `Copy`, which the emitter
    turns into a phi, and a call's result may be its continuation's
    parameter. It may also be the function's own parameter, since
    `cont_split` names a continuation's resume parameter after the block it
    resumes in;
  - `use before definition`: a forward must-analysis over the reachable
    blocks. Unreachable ones are skipped, because `promote_tail_calls` leaves
    a promoted call's continuation behind with a parameter nothing defines.
    Of what a call holds across it, only `owned` and `scoped` must be
    defined: `lent` is everything lowering had in scope, which `cont_split`
    narrows to the live variables;
  - `join`: every reachable edge into a block with parameters writes each of
    them. Without the `Copy` the phi has no value from that predecessor;
  - `reference count on a raw word`: `dup`, `drop`, `FreeShell`, `IsUnique`
    and `DropReuse` never take a word LIR made raw (an untagged integer,
    float or boolean, a raw pointer, a constructor tag, raw arithmetic, or a
    `Copy` of one). This is narrower than "only heap-typed values": the
    runtime checks a tagged word's tag, so a `dup` of a tagged `Int` is
    legal, and a raw word is what it would misread as a pointer.
- **`--verify-each`** (hidden; `FLUX_VERIFY_EACH=1`; `src/shared/verify_each.rs`).
  It turns the module cache off, since a cached module skips the passes.
  - Core: lint (`lint_core_expr`, with every top-level binder in scope) after
    each of the simplifier's ten passes and the three normalization passes,
    beside the Aether contract check those already had. `E998` "after
    `<pass>` in `<definition>`".
  - Aether: the contract after `insert_dup_drop`, `drop_spec`, `fusion`,
    `reuse`, `reuse_spec`, `held` and, for a consuming clone,
    `share_with_original`. Before `reuse` a unique path that has not disposed
    of its cell yet is not a failure, because `reuse` is the pass that reuses
    or frees it. The passes return plain expressions, so the first failure is
    kept and `lower_with_clone_names` reports it, `E999` "after `<pass>`".
  - CFG: `validate_ir` already ran after every CFG pass. Its failure was a
    warning with no code and no pass, which parity did not count as a crash.
    It is now an error on every build, `E997` "The CFG IR is invalid after
    `<pass>`", and parity counts `E997` as a crash. Since 2026-12-28 an
    ordinary compile checks the CFG once, after the last pass, and only
    `--verify-each` checks it after every pass and names the one that broke it.
  - LIR: `lir::verify` after lowering, `promote_tail_calls`,
    `run_async_outline` and `cont_split`, `E997` "The LIR is invalid after
    `<stage>`". The compiler stops before emitting LLVM from a broken LIR.
- **Where it runs.** Two parity ways, `vm_verify` and `llvm_verify`
  (`--optimize --verify-each`), each compared with its opt way; a skip of the
  opt way carries over. The VM never builds LIR, so without `llvm_verify` the
  LIR checks would not run in parity. verify runs both in every main parity
  step rather than only when the diff touches a pass, for the reason §12
  dropped the same gating for the opt ways. `cargo xtask fuzz` runs them by
  default, and the reducer has both ways, so a check that fails makes its
  way differ from the opt way and reduces like a mismatch.
- **What the first run found (2026-11-22).** Checked: `tests/parity`,
  `tests/programs/type_classes`, `tests/programs/generics`, `tests/flux` and
  `tests/programs/aether` under `vm_opt,vm_verify,llvm_opt,llvm_verify`, plus every
  one of those files natively with `--verify-each` by hand. Result: 334
  fixtures, 0 mismatches and no compiler bug. What the first runs did turn
  up was rules wrong about the IR, each fixed with a unit test:
  - Aether's "a unique path disposes of its cell" failed after `drop_spec`
    in the standard library. `reuse` is the pass that disposes of the cell,
    so the rule waits for it.
  - A continuation's resume parameter is also its block's parameter.
  - A call's `lent` list is not a list of live variables.

  A planted bug, not committed, shows what `--verify-each` buys: LIR
  lowering forgetting one edge's `Copy` into a join parameter. Plain native
  builds stop in clang with "PHINode should have one entry for each
  predecessor", which names nothing in Flux. `--verify-each` stops with
  `E997` "[join] in `pick_pick`, block 2: the edge to block 1 does not write
  its parameter v3", after `lowering`.
- **Cost.** Over `tests/parity` with 13 jobs, `vm_verify` took 0:07 and
  `llvm_verify` 0:53, against 0:50 for `llvm_opt`. So the two ways add about
  as much as the native opt way does.
- **Types are out of scope here.** A typed Core lint, which re-checks every
  binder's annotation and every application against Core's types, as GHC's
  does, is a larger change that needs its own proposal. It is listed under
  Future possibilities.

### §15 Garbage-free checks

Perceus, which Aether follows, promises that a program frees each value as soon
as it is dead. Parity compares outputs, so a leak, an extra `dup` or a lost
reuse passes every way. Today:

- the native debug heap (`--debug-heap`, `FLUX_DEBUG_HEAP` in
  `runtime/c/rc.c`) catches a use after free or a double drop, with both sites;
- the VM's `src/runtime/leak_detector.rs` counts allocations by kind but not
  frees.

The checks:

- **Live blocks at exit.** The debug heap keeps a count of live blocks, and a
  list of their allocation sites. `flux_rt_shutdown` reports each block still
  live, up to ten with sites, and exits with a distinct code. The VM's leak
  detector counts frees as well, and `--leak-check` makes the VM report the
  same at exit. Values that live for the whole program, such as globals and
  interned constants, are counted separately and excluded.
- **A `llvm_heap` parity way:** native with `--debug-heap`, failing on a leak or
  a heap error. verify runs it over `tests/parity` and `tests/programs/aether`.
- **Expected counts.** Fixtures in `tests/programs/aether/` may state what Aether must
  achieve, checked against the `--metrics` counts (§12):
  `// expect-reuse: >= 1`, `// expect-allocs: 3`. A pass change that loses a
  reuse then fails a fixture, not only a benchmark.
- **Sanitizers.** An occasional run (`cargo xtask sanitize`) builds
  `runtime/c` with AddressSanitizer and UndefinedBehaviorSanitizer and runs the
  native ways over `tests/parity`, as Lean's CI runs a sanitizer job.

**As built (S15, finished 2026-11-22).** The debug heap's live-block list and
`--leak-check` (exit 3, up to ten blocks with their sites), the `llvm_heap`
way and verify's heap parity step, `// expect-reuse:` and `// expect-allocs:`,
and `cargo xtask sanitize` were built in October, alongside the leak fixes
that 0189 and the Perceus audit (rows PA and PF) set the order of. Two things
differ from the plan:
- **The VM has no leak check.** Its values are Rust `Rc`s, which Rust frees
  whatever Aether's drops say, so a VM leak could only be an `Rc` cycle or
  state kept at exit, never a missing drop. A VM `--leak-check` and a
  `vm_heap` way would test Rust, not Aether, so they were dropped; `llvm_heap`
  is the leak check.
- **A leak fails unless a marker allows it.** `// expect-leak: <way> <= <n>:
  KI-nnn` (also as a `parity.dir` line) allows a heap way up to `n` blocks at
  exit, citing an open known issue, as a skip must. A leak with no marker, or
  more blocks than its marker allows, is `EXPECTED_OUTPUT_MISMATCH` naming the
  first block's allocation site. A file's own marker that no longer leaks
  reports `UNEXPECTED_PASS` under `--check-skips`. This was written in October
  (`feat/heap-leak-gate`) while nearly every program leaked, and merged once
  only nine files did: `tests/parity/parity.dir` marks them under KI-202,
  KI-209, KI-210 and KI-211, and `tests/programs/aether` leaks nothing.

The exit, checked 2026-11-22 with neither plant committed:
- `llvm_heap` over `tests/parity` and `tests/programs/aether`: 213 files, 0
  mismatches, the nine marked leaks, no stale marker. Heap ways take
  `--timeout 60`, as verify passes: the debug heap records a stack at every
  allocation, and two allocation stress tests take over 20 seconds on it.
- A planted missing drop (LIR lowering forgets every drop in `main`) fails 44
  files, each with its first allocation site, such as `4 blocks live at exit,
  first a String (16 bytes) allocated at main (aether_dead_let_ki172.flx:35:17)`.
- A planted lost reuse (a list cell is never reused, in `reuse.rs` and
  `reuse_analysis.rs`) fails 8 of the 22 `tests/programs/aether` fixtures through
  their `expect-reuse` counts, such as `aether_reuses is 0` against
  `// expect-reuse: 1` in `bench_reuse.flx`, while every program still
  prints the same. Removing the reuse pass whole is not a usable plant: the
  Aether verifier rejects the plan (`ShellNotDisposed`) before parity runs.

### §16 Support census

The checks above guard what is already tested. They do not say what Flux
supports: verify executes 427 of the 1,521 `.flx` files (the four main parity
directories, `examples/guide` and the debug fixtures). The other files are only
compiled, on one pipeline. `tests/programs/type_system` (308 files), effects, async,
aether, `aoc`, `Modules` and `runtime_errors` are never run.

**Why `parity-check` cannot simply be pointed at everything today:**

- It drops every file without `fn main` (455 files) and never reports them
  (`should_skip_fixture`, `src/parity/cli.rs`).
- `classify_exit` (`src/parity/runner.rs`) reports a Rust panic as
  `RuntimeError` and an internal compiler error as `CompileError`, so a crash
  can compare equal to an ordinary error.
- `is_native_skip` turns a native failure into SKIP. Its strings ("llvm
  compilation failed", "unsupported CoreToLlvm") are no longer printed; native
  prints "native lowering failed", "native module compilation failed" and
  "llvm module pipeline failed".
- A file with no header is expected to succeed, so the 20 `runtime_errors`
  files, which fail on purpose, would count as failures.
- It runs one file and one way at a time, prints text only, inherits stdin
  (`tests/replay/fixtures/stdin.flx` blocks until its timeout), and keys its
  per-file cache by file stem, which collides once files run in parallel.
- No diagnostic is marked "unsupported". Gaps surface as panics, E998/E999,
  native-only runtime errors (E1200, E1201), the VM's "native-backend only"
  error, or the E040 and E308 "not supported" messages.

**Classes,** one per file and way:

| class | meaning |
|---|---|
| `works` | succeeds, agrees with the other ways, and matches its expected output |
| `wrong` | succeeds, but its output differs from another way's or from the expected block |
| `expected-error` | declared `compile_error` or `runtime_error`, and failed that way with the declared codes |
| `rejected` | a compile error where success was expected; a **backend gap** when another way of the same file works |
| `crashed` | a panic, an internal compiler error (E061–E070), E998, Aether verification, a signal, a native lowering or link failure, or a timeout |
| `compile-only` | no `main`: compiled, not run |
| `not-run` | `skip:`, an unmet `requires:`, outside the file's `// parity:` line, or `skip-way:` |

**`parity-check` changes:**

- `ExitKind::Crash`, set by `classify_exit` for the crash markers above. It
  never compares equal to an ordinary error, in plain parity runs too.
- `is_native_skip` keeps only the debug ways' "lldb is missing" skip. Its other
  strings were never printed any more; a native compile failure is now a
  `Crash` or a diagnostic, compared like any other result.
- Children get a null stdin, so a fixture that reads stdin sees end of input
  instead of waiting. The cache directory is keyed by the file's whole path.
- `--jobs N` runs N files at once, each file's ways in sequence, and prints
  results in file order.
- `--census <out.tsv>` writes one row per file and way: file, way, exit kind,
  class, error codes, stdout hash, milliseconds, verdict, KI. Under it, files
  without `main` run like any other (they compile and exit), with `--root` set
  above a dotted module name's folders; a file's `// parity:` line limits its
  ways, by backend, instead of being overridden by `--ways`; benchmarks are
  listed as not run.
- `requires: network` joins `unix` and `windows`; it is unmet unless
  `--allow network` is given.

**Feature tags.** `flux features <file>…` (hidden) parses each file and prints
its tags, from a walk of its syntax tree (`src/ast/features.rs`): effect annotations, user effects, effect rows, handlers, parameterized
handlers, sealing, classes, instances,
deriving, associated types, modules, imports, ADTs, match, nested patterns,
records, interpolation, lists, arrays, tuples, hashes, closures, recursion,
do blocks, mutation, annotations, generics, type aliases, `fip`, intrinsics,
`select` and async. A `// feature: a, -b` header adds or removes tags, as
test262's `features:` does. The file's directory is a second, coarse tag.

**`cargo xtask census [--tag T] [--jobs N] [--ways W] [--base T] [--allow …] [<dirs>…]`:**

1. Builds flux and runs `parity-check --census` over `examples`, `tests` and
   `lib` from the repository root, with `--jobs 4` and the ways
   `vm,llvm,vm_opt,llvm_opt`.
2. Tags every file with `flux features` (one process for the whole corpus,
   about 0.2 s).
3. Parses `docs/known_issues.md`: a heading with "FIXED" or "NOT
   REPRODUCIBLE" is resolved whatever its section; a fixture path cited in an
   entry links that entry to the file. Every failing row gets a KI, from its
   `skip-way:` or a citation, or is listed as **unfiled**.
4. Writes `.verify/census_<tag>/`: `census.tsv`, `matrix.tsv`
   (feature × way × class counts), `unfiled.txt`, `summary.txt` and a
   self-contained `census.html` with a pass rate per way, the matrix coloured
   by the share that works, the files behind each cell, the backend gaps and
   the unfiled list.
5. With `--base T`, lists what newly works and newly fails since census `T`,
   as crater does.

**Folder defaults.** About 150 of the files the first census reported are
snapshot-tested or carry `// dbg:` scripts, so a new header line would move
the line numbers those pin. A `parity.dir` file gives directives to a whole
folder, or to one named file in it, as LLVM lit's `lit.local.cfg` does; a
file's own header still wins. Three directives came with it: `expect: any`
for diagnostic demos (the ways must agree and none may crash; snapshots pin
the messages), `stdout: varies` for programs that print the clock, timings or
the host's core count, and `census-skip:` for fixtures another harness drives.

**Fixture hygiene.** The first census will report files whose headers are
missing or wrong. They are fixed in their headers, not filed: `expect:
runtime_error` and codes for `tests/programs/runtime_errors`, the prose `// Expected
Error:` lines in `tests/programs/diagnostics` turned into `expect-error` headers, and
`requires: network` or `stdin` on the fixtures that need them. Every remaining
failure is a bug and gets a KI.

**Result** (2026-10-17, five runs, c1 to c5). Supported went from 87–88% to
98.7–99.9% on every way. c1 had 741 failures, 739 of them unfiled; c5 has 39,
each joined to an open KI:

| way | c1 | c5 |
|---|---|---|
| vm | 88.0% | 99.9% |
| llvm | 87.5% | 99.3% |
| vm_opt | 87.5% | 99.3% |
| llvm_opt | 86.9% | 98.7% |

- **New bugs filed:** KI-105 to KI-113. The worst three are `--optimize`
  hiding type errors (KI-105), a native `--optimize` nested-match miscompile
  (KI-106), and native async and HTTP crashes (KI-108). KI-103 grew a second
  shape.
- **Fixtures repaired:** most of the rest were header gaps, plus 17
  `tests/programs/type_system/failing` fixtures that had never found their imports.
- **Harness problems the census exposed:**
  - `expect: error` was read silently as success;
  - the examples snapshot harness ignored `// root:`, so 27 snapshots pinned
    a module-path error that only that harness produced;
  - a strict-only fixture had no way to say so (now `// flags: --strict`).
- **The remaining 18 gaps**, where one way handles a file and another fails:

  | how many | where it fails | KI |
  |---|---|---|
  | 9 | native only | KI-103, KI-107, KI-108, KI-109, KI-110 |
  | 7 | `--optimize` on both backends | KI-105 |
  | 1 | native `--optimize` | KI-106 |
  | 1 | VM only | KI-111 |

### §17 Staging

| stage | change | exit |
|---|---|---|
| S1 ✓ | verify counts `EXPECTED_OUTPUT_MISMATCH` and the `parity-check` exit code (§1) | A deliberately broken expected block in `examples/guide` makes `debug build parity` FAIL. Any failure this uncovers is fixed or filed as a KI. |
| S2 ✓ | `// skip-way:` (§2); whole-fixture skips narrowed; the main parity step records instead of noting | Unit tests in `src/parity/fixture.rs` for parsing, including the KI requirement. Main parity on `feat/debugger` has 0 MISMATCH, with every skip naming a KI. |
| S3 ✓ | `vm_opt` / `llvm_opt` and the opt check (§3); added to verify's main parity | `parity-check tests/parity --ways vm,vm_opt,llvm,llvm_opt` has 0 MISMATCH, after fixes or KI skips. The verify run-time increase is recorded in §3. |
| S4 ✓ | Dump hashes in sweeps, `compare --content`, `verify --cmp`, `sweep --determinism` (§4); the CFG lowering order fix | `cargo xtask sweep --determinism` reports 0 differences for `cfg`, `core` and `core-opt`. `verify <tag> --base main --cmp` on a no-op change passes; on a dump-printer change it fails and names the files. `compare.rs` unit tests. |
| S5 ✓ | Checked skips: `UNEXPECTED_PASS` and open KIs only (§8) | Unit tests for both. Moving a KI that a fixture names to `## Resolved` gives a metadata error; deleting a skipped bug's cause, not committed, gives `UNEXPECTED_PASS`. |
| S6 ✓ | Normalized hashes, sampled determinism in verify, `aether` and `lir` sweeps, cache determinism (§9) | Undoing the S4 lowering fix, not committed, fails verify's determinism sample and reads `numbering` in `compare --content`. The new sweeps' cost is recorded here. |
| S7 ✓ | `cargo xtask rewrite` with `reorder`, then `rename` and `let-wrap` (§10) | Every rewrite of `tests/parity` and `examples/guide` compiles and matches; each mismatch is fixed or filed as a KI. A planted order bug, not committed, is caught by `reorder`: predeclaration forgetting the functions written after `main` (78 copies no longer compile, against 1). (Undoing the S4 lowering fix, planned here first, changes only numbering, so no output; S6's determinism sample catches it. `binding_groups` in source order, planned next, changes nothing `reorder` touches: it orders statements inside blocks, not top-level items.) |
| S8 ✓ | The generator and `cargo xtask fuzz` (§6) | Unit tests: the same seed gives the same text; 200 seeds compile with 0 generator failures (an ignored test that runs `flux --dump-core`). A planted miscompile under `--optimize`, not committed, is found within `--count 200`. (200 of 200 compile with 0 generator failures and 0 internal errors; the run itself is the compile check, so there is no ignored test. The planted `+` fold made 47 of 200 mismatch. Found KI-172 and KI-173.) |
| S9 ✓ | `cargo xtask fuzz reduce` (§7) | The planted miscompile's case shrinks to at most 10 lines. Reducer unit tests on a fake oracle. (69 lines to 3 in 0:25. 12 unit tests: the passes on their own, and ddmin, the whole reducer and the tester on fake oracles. Found on the way: a timeout left the program flux built running.) |
| S10 ✓ | The `behaviour` check, with `--base` on every verify, via `parity-check --behaviour-of` (§11) | A planted change to a `print` builtin's output, not committed, fails it and names the files; a no-op change passes. (No-op: 394 fixtures, 0 differ. A planted parser change, `42` parsed as `43`, failed 46 files with their first differing lines; main parity caught 27, through expected output. `verify s10 --base s14 --cmp` passed, behaviour 0 files in 0:20.) |
| S11 ✓ | `parity-check --jobs` (built in S16) and verify's `--jobs`; `flux --metrics`, `metrics.tsv` and the `metrics` step with `--accept-metrics`; `verify --quick` became `--only`/`--skip`; opt ways only on optimizer changes dropped (§12) | Main parity with `--jobs 1` and with the default gives the same verdicts, the default faster; the times are recorded here. A planted extra VM allocation, not committed, fails the `metrics` step until `--accept-metrics`. (2:44 against 15:00, 332 verdicts the same; the plant made 528 `vm_allocs` counts worse. Found KI-212: async run counts depend on scheduling.) |
| S12 ✓ | `// dbg-check:` (§5), checks added to all 21 debug fixtures | Debug parity 21/21. Changing one expected local makes both the parity run and `parity_debug_tests` fail. (22 fixtures, blessed by `--bless`, 22/22. Changing `x = 1` to `x = 7` in `closures.flx` gives `EXPECTED_OUTPUT_MISMATCH` naming `vm_debug` and check 3 of 10, and fails `parity_debug_tests` with the same check. Found a VM reducer bug that merged the values of consecutive commands into one sorted group.) |
| S13 ✓ | `--opt-bisect-limit` and `cargo xtask bisect-opt` (§13) | A planted wrong rewrite in one Core pass, not committed, makes a fixture mismatch under `vm_opt`; `bisect-opt` names that rewrite. With `-1`, the rewrite count is the same on every run. (A wrong `IAdd` fold, opt-only, named as `constant_fold: fold IAdd in f` in 11 runs; `-1` gives identical lines on two runs, VM and native. `verify s13` passed with 0 mismatches.) |
| S14 ✓ | `lir::verify`, `--verify-each`, the `vm_verify` and `llvm_verify` ways; an invalid CFG is an internal error, `E997` (§14) | Unit tests per LIR rule. A planted malformed rewrite, not committed, fails `--verify-each` naming its pass, where plain parity shows only wrong output. Main parity under `vm_verify` has 0 failures, after fixes or KIs. (334 fixtures under both verify ways, 0 mismatches. The plant, a join `Copy` LIR lowering forgets, stops plain native builds in clang with an LLVM error; `--verify-each` names the edge, after `lowering`. `verify s14 --base main --cmp` passed: 0 changed dumps, main parity 0 MISMATCH with both verify ways, in 3:26.) |
| S16 ✓ | The support census (§16): `ExitKind::Crash`, `--jobs`, `--census`, `requires: network`, `flux features`, `cargo xtask census` | Every file and way in the corpus is classified; every failure has a KI or a header fix, so the unfiled list is empty; the matrix is published. Plain parity over `tests/parity` gives the same verdicts as before, except crashes now reported as such. |
| S15 ✓ | Live blocks at exit, the `llvm_heap` way, expected counts, `cargo xtask sanitize` (§15) | `llvm_heap` over `tests/parity` and `tests/programs/aether` reports 0 leaks, after fixes or KIs. A planted missing `drop`, not committed, fails it with the allocation site. A removed reuse fails an `expect-reuse` fixture. (213 files, 0 mismatches; the nine files that still leak carry `expect-leak` markers citing KI-202 and KI-209 to KI-211, and an unmarked leak now fails. A planted missing drop in `main` fails 44 files with their sites; a planted lost list reuse fails 8 `expect-reuse` fixtures. The VM leak check was dropped: the VM frees by Rust's `Rc`.) |
| S17 ✓ | Whole programs from the generator, in four parts (§6): S17a generics and type classes, S17b records and closures as values, S17c effects and handlers, S17d async and modules | For each part: 200 programs of one seed that use it compile with 0 generator failures; a planted miscompile in that part's lowering (a dictionary's methods swapped on one backend, a clause that resumes with the wrong value), not committed, is found within `--count 200` and reduces to at most 15 lines; every mismatch is fixed or filed. S17d's programs print the same output on 10 reruns of each way. (S17a: plant found in 22 of 200, reduced to 13 and 11 lines, KI-175 fixed. S17b: 200 of 200 agree, plant found in 39 of 200, reduced to 7 lines, KI-180 to KI-183 filed. S17c: 199 of 199 agree with one internal error filed as KI-186, plant found in 154 of 199, reduced to 8 to 13 lines. S17d: `--with async` and `--with modules` each 200 of 200 agree with 0 varying over 10 reruns; their plants reduce to 12 and 9 lines; KI-187 fixed.) |

S1 comes first, since without it the later stages could fail silently. S2 and S3
go together: the opt ways will find divergences, and S2 is how they are recorded
while they are open. S9 needs S8, and S17 needs both. S6's shuffling and S11's counts need nothing else. The expected
counts in S15 use S11's `--metrics`. The rest are independent of each other.

Stage numbers name the stages; they are not the order of work. The intended
order is S16, S5, S6, S7, S13, S15, S8, S9, S17, S14, S10, S11, S12: the census
first, since the goal is to know what works and what does not, then cheap
invariants, then the tools that turn a found mismatch into a named cause (S13) and
the check for the bugs parity cannot see (S15), then the generator. S17 follows
S9 directly: in its first 400 programs S8's subset found three new bugs and
reached a known one (KI-172 to KI-174, KI-116), and once they were fixed seeds 1
to 3 found nothing, so the next bugs are in the parts of the language it doesn't
generate.

**Why this order.** The first four stages showed where the bugs are. Counting
failures that were already printed (S1, S2) uncovered 11 of them, three of
them real bugs (KI-102 to KI-104). Comparing a run with itself (S4) found
non-deterministic lowering in its first run. The opt ways (S3), the most
expensive addition at about 6½ minutes a run, found nothing. So the cheap
invariants (S5–S7) go before the generator (S8, S9), and `dbg-check` (S12),
which guards debug output that already agrees 21/21, goes last.

## Drawbacks
[drawbacks]: #drawbacks

- **verify gets slower.** Two more ways in the main parity step, full dumps on
  disk, and expected checks. The content comparison itself is cheap. The opt ways
  are not: §3 records the cost, and the ways can move to an opt-in flag if it is
  too high. With `--jobs` (§12) they cost under a minute, so they stay on.
- **Disk use.** Each run keeps a folder, `.verify/<tag>/`, at the repository
  root. `.gitignore` lists `.verify/`, so nothing in it is ever committed; `FLUX_VERIFY_OUT` moves it elsewhere. Sweeps keep dump hashes, not
  dumps, plus the compiler they ran (about 20 MB). `cargo xtask prune --keep <n>
  [--keep-tag <tag>]… --yes` deletes old runs. Until S4 the outputs piled up,
  never pruned, under `.git/parked/out/`, which reached 1.5 GB.
- **Skips can rot.** A `// skip-way:` that outlives its bug hides a regression in
  that way. Requiring a KI per skip keeps them listed in `known_issues.md`.
- **Every optimizing rewrite must report to the bisection counter (§13).** A
  pass that forgets is invisible to `bisect-opt`. A unit test runs each Core
  pass on a fixture it changes and checks that the counter moved.
- **Rewrites and checked skips are code to maintain.** The rewriter parses
  top-level items with text rules, not the compiler's parser, so new syntax
  can break it. Its failures are counted on their own line, as the
  generator's are.
- **The generator is code to maintain.** It must track surface syntax. Generator
  compile failures are reported separately so that syntax drift shows up at once,
  rather than as missing coverage.

## Rationale and alternatives
[rationale-and-alternatives]: #rationale-and-alternatives

- **A separate allowlist file instead of `// skip-way:`.** Rejected. Parity
  metadata already lives in fixture headers (`tests/parity/CONVENTION.md`), and a
  skip next to the program it describes is removed along with the program.
- **Snapshot every dump with insta instead of `--cmp`.** Rejected. The corpus is
  every `.flx` file in the repository, and most dump changes are intended. `--cmp`
  is for the commits that claim to change nothing. Its baseline is the base tag,
  not a file that has to be blessed.
- **proptest or cargo-fuzz for the generator.** Rejected for now. Coverage-guided
  fuzzing of the parser finds crashes, not miscompiles, and proptest's shrinking
  works on its value tree, not on Flux source. A std-only generator also keeps
  xtask free of dependencies.
- **Expected transcripts as separate golden files for debug parity.** Rejected.
  The `// dbg:` script is already in the fixture, and `dbg-check` lines next to
  it say what each step should show.

## Prior art
[prior-art]: #prior-art

- **Go, `toolstash`.** `toolstash save` keeps the current compiler, and
  `toolstash -cmp` rebuilds the standard library with the new one and compares the
  object files byte for byte. It is the model for §4.
- **Rust, crater.** Compiles every crate with a base and a head toolchain and
  reports what newly fails. verify's existing `--base` sweep comparison is the
  same idea at repository scale.
- **Zig, behavior tests.** Each test runs on several backends (LLVM, self-hosted
  x86_64, C, wasm) and skips the ones it is known to fail on, in the test itself.
  This is the model for §2.
- **GHC, testsuite ways.** Each test runs in several modes (`normal`, `optasm`,
  `ghci`, `threaded`…) and output must agree. This is the model for §3.
- **rustc, `tests/debuginfo`.** `gdb-command`/`gdb-check` and
  `lldb-command`/`lldb-check` directives in the test source. This is the model for
  §5.
- **LLVM, FileCheck.** The in-order matching used by `dbg-check`, which
  matches whole lines where FileCheck matches substrings (§5).
- **test262 and test262.fyi.** Each JavaScript conformance test lists the
  features it uses; every engine runs the whole suite, and the results are
  shown per feature and per engine. The model for §16's matrix and its
  `// feature:` header.
- **Zig, GHC and the Oils spec tests.** Zig reports each backend's share of
  passing behaviour tests; GHC's `expect_broken(#ticket)` ties each known
  failure to a ticket and lists the unexpected ones; Oils publishes a table of
  shells × test cases. The models for §16's per-way rates, KI join and page.
- **LLVM lit and pytest, `XFAIL`/`XPASS`.** A test marked as failing that
  passes is reported (`XPASS`), and fails under pytest's `strict=True`. This is
  the model for §8.
- **EMI, Equivalence Modulo Inputs (Le, Afshari and Su, PLDI 2014).** Mutates
  programs in ways that cannot change their output on given inputs, and found
  hundreds of GCC and LLVM bugs. This is the model for §10.
- **LLVM, `-opt-bisect-limit`.** Numbers optimization passes and skips those
  past a limit, so a miscompile is bisected to one pass. The model for §13.
- **rustc `-Zvalidate-mir`, Swift `-sil-verify-all`, Scala `-Ycheck:all`, GHC
  `-dcore-lint`, Go `-d=ssa/check/on`.** IR checkers run after every pass. The
  models for §14. Go's `ssa/check/seed`, which randomizes value order, is the
  model for §9's shuffling.
- **rustc-perf and GHC's performance tests.** Deterministic counts compared with
  the base, with per-metric tolerances and an explicit accept step. The models
  for §12's metrics.
- **Lean 4's CI.** A sanitizer job over the runtime. The model for §15's
  `cargo xtask sanitize`.
- **Perses and llvm-reduce.** Reducers that only produce well-formed programs.
  The model for §7's syntax-aware passes.
- **Csmith and YARPGen.** Random, well-defined C programs compared across
  compilers and optimization levels; C-Reduce shrinks the failures. These are the
  models for §6 and §7.

## Unresolved questions
[unresolved-questions]: #unresolved-questions

- Whether `UNEXPECTED_PASS` (§8) should fail verify on `main`, where the fix
  cannot be on another branch.
- Whether `rewrite` (§10) should handle fixtures with modules, by rewriting each
  module's file.
- Whether `--cmp` should also compare the full dumps of files that are rejected on
  both sides, for example diagnostic text. Today only `ok` files are compared.
- How generated programs should treat `Int` overflow, once its semantics are
  pinned down on both backends.

## Future possibilities
[future-possibilities]: #future-possibilities

- Multi-shot handlers in generated programs, after S17c's single-shot ones.
- Generated `-g` programs with generated `// dbg:` scripts, feeding debug parity.
- A nightly or weekly fuzz run on the CI runners, with seeds recorded in the
  report.
- `--cmp` over LLVM IR (`--dump-lir-llvm`) as a further sweep.
- A typed Core lint that re-checks every binder and application against Core's
  types, as GHC's Core Lint does (§14), in its own proposal.
- Translation validation of the emitted LLVM IR with Alive2, for the passes
  Flux asks LLVM to run.
- More rewrite kinds: inlining a single-use `let`, splitting a module in two,
  turning a `match` on `Bool` into `if`.
