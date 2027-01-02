# Benchmarks

Benchmark sources are organized by language:

- `benchmarks/flux/`
- `benchmarks/elixir/`
- `benchmarks/erlang/`
- `benchmarks/go/`
- `benchmarks/haskell/`
- `benchmarks/koka/`
- `benchmarks/ocaml/`
- `benchmarks/python/`
- `benchmarks/rust/`

## Curated Suite

The benchmark suite is split into a smaller `core` set, a broader `extended` set, an
`effects` set of programs written with effect handlers, a `classic` set from nofib and
the Benchmarks Game, and a `runtime` set whose fibers pass values over channels.

Core benchmarks:

- `binarytrees`: recursive allocation, tree traversal, and baseline VM and native overhead
- `cfold`: nested ADTs, recursive rewrites, and constructor-heavy control flow
- `deriv`: symbolic AST transformation and pattern-heavy recursive simplification
- `nqueens`: backtracking search and branch-heavy recursion
- `qsort`: in-place array updates and recursive partitioning
- `rbtree_del`: balanced-tree updates, deletion, and nested constructor matching
- `nbody`: float arithmetic, five planets stepped through their orbits
- `tak`: call overhead, from the Takeuchi function's deep non-tail recursion

Extended benchmarks:

- `rbtree_ck`: normalized red-black-tree construction baseline
- `rbtree`: insert-focused red-black-tree variant
- `rbtree2`: alternate red-black-tree variant with a different value shape
- `sfib`: a tail-recursive loop over 32-bit ints that wrap
- `rbtree_poly`: red-black-tree insertion with keys of any type, compared through the `Ord` class
- `lookup`: a long list searched to its end with a closure, again and again
- `pyth`: three nested folds whose steps are closures over the outer folds' values
- `hamming`: ordered lists merged into new ones that share their tails

Classic benchmarks, from GHC's [nofib](https://gitlab.haskell.org/ghc/nofib). nofib's
Haskell is lazy; each Flux program says in its header where it had to be made strict, and
the ports follow the Flux program:

- `exp3_8`: Peano naturals, 3^8 built by repeated addition onto a shared tail
- `clausify`: a formula rewritten to clausal form in passes of nested pattern matches
- `lambda`: an interpreter for a lambda calculus with closures and environment lists
- `life`: the Game of Life on a board kept as lists of rows
- `knights`: Warnsdorff's knight's tour, with the visited squares searched in a list
- `boyer`: the Gabriel benchmark, a theorem rewritten with a table of lemmas
- `constraints`: five n-queens solvers, among them backmarking, backjumping and forward checking

Also classic, from the [Benchmarks Game](https://benchmarksgame-team.pages.debian.net/benchmarksgame/).
Each program follows the reference programs' algorithm; its header says what it prints
where the original writes a file or formatted floats, since Flux has no fixed-precision
float formatting and no conversion from Int to Float:

- `fannkuch_redux`: pancake flips over every permutation, in arrays updated in place
- `spectral_norm`: the power method on an implicit matrix, in Float arrays
- `mandelbrot`: the Mandelbrot set packed into bytes, as a hash of the bytes
- `fasta`: three DNA sequences written as FASTA, a line at a time
- `k_nucleotide`: k-mer counts in a sequence, in maps keyed by string

Effects benchmarks, from [effect-handlers-bench](https://github.com/effect-handlers/effect-handlers-bench),
`counter` and `mstate` from [Koka](https://github.com/koka-lang/koka)'s `test/bench`, and the
`rec_` pairs from OCaml's [sandmark](https://github.com/ocaml-bench/sandmark):

- `countdown`: a state handler's counter, read and written once per turn down to 0
- `iterator`: a range from 0 to `n`, emitted one value at a time into a handler's sum
- `counter`: a state handler counted down to 0 beside the loop's own step count
- `generator`: a tree walk's yields kept as a stream of resumes, pulled to the end
- `triples`: the decreasing triples that sum to `n`, found by a flip resumed twice at every choice
- `tree_explore`: every path of a tree explored by a choose resumed twice, under a state kept across the branches
- `parsing_dollars`: a parser that reads, emits and stops through three handlers, one of whose clauses performs into the next
- `fibonacci_recursive`: doubly recursive Fibonacci with no effects, the group's baseline
- `product_early`: an abort, whose clause never resumes, from 1000 frames deep
- `resume_nontail`: a clause that works on what its resume returns, the resumes nested deep
- `nqueens_choice`: backtracking through a `pick` resumed once per row, and a `fail`
- `handler_sieve`: the primes below `n`, each one a handler that forwards the numbers it doesn't divide to the one outside it
- `mstate`: `counter`'s state held by a handler whose clauses give back functions of it, so the resumes nest one per perform
- `rec_ack`, `rec_fib`, `rec_tak`, `rec_motzkin`, `rec_sudan`, `rec_evenodd`: recursive functions with a handler installed around their calls, which nothing performs to

Each effects program but `fibonacci_recursive` has a direct-style twin,
`benchmarks/flux/<name>_direct.flx`: the same computation without effect handlers. Their
time ratio is the effect overhead. The other languages' ports follow the twin, except
OCaml's, which use OCaml 5's effect handlers where a clause resumes at most once.

Runtime benchmarks, which measure `Flow.Async` and `Flow.Channel`: the VM's scheduler is
Rust, the native one is linked into the program. Each Flux program runs its fibers on one
worker, with `run_async_with_workers(1, …)`, so the ports run on one core too: Go sets
`GOMAXPROCS` to 1, Erlang and Elixir get one scheduler (`+S 1`), Haskell runs on GHC's
non-threaded runtime, OCaml on a fiber scheduler written with its effect handlers in each
port, and Python on `asyncio`. Rust's standard library has no green threads, so its ports
use OS threads and `std::sync::mpsc`, on as many cores as the OS gives them. Koka's
standard library has no channels, so there are no Koka ports.

- `ping_pong`: a number passed back and forth between two fibers over two rendezvous channels
- `chameneos`: the Benchmarks Game's chameneos-redux, creatures meeting through a mall fiber

A third, `fanout`, n tasks spawned onto `Flow.Task`'s threads and joined, waits on
KI-293: natively joining many tasks takes time quadratic in their number.

## Tools

The harness is `cargo xtask bench` (`xtask/src/bench/`). It runs the same way on Linux,
macOS and Windows. It needs [hyperfine](https://github.com/sharkdp/hyperfine). Profiling
uses [samply](https://github.com/mstange/samply), and comparing criterion runs uses
[critcmp](https://github.com/BurntSushi/critcmp). All three install with cargo:

```bash
cargo install --locked hyperfine samply critcmp
```

## Running

```bash
cargo xtask bench nqueens          # one benchmark
cargo xtask bench core             # or extended, effects, classic, runtime, or all
```

The harness first builds a release `flux` with the native backend and the Rust ports
(`--no-build` skips this). Each benchmark runs Flux twice: on the VM (`<name>/flux`), and
as a native binary emitted with `-O` into `target/bench/` (`<name>/flux-native`). The
native case times only the compiled program, not the compiler. The Python, Haskell
(`ghc`), OCaml (`ocamlopt`), Erlang, Elixir and Go ports are compiled into `target/` when
their toolchain is on `PATH`. A case whose toolchain is missing is skipped with a note. A
port that fails to build stops the run with the compiler's error.

An effects benchmark also times its direct-style twin, on the VM (`<name>/flux-direct`)
and natively (`<name>/flux-native-direct`). The report adds a line giving the effect
overhead on each backend, the time with handlers over the time in direct style, and a
group's summary adds the two as columns.

Before timing, every case runs once and must print what the Flux VM prints. A port that
prints something else stops that benchmark before it is timed, and the run fails. Flux's
`print` shows a String in quotes, and the check ignores those quotes. `--no-check` skips
the check. The VM's check run also writes its `flux --metrics` counts.

Each program also has a parity fixture at a small size, `tests/parity/bench_<name>.flx`
(`effect_bench_<name>.flx` for an effects program and its twin), and a test in
`xtask/src/bench/table.rs` checks that none is missing. `cargo xtask verify --base` runs
the fixtures with `--metrics`, so a change that makes a program's VM counts worse than
the base's fails its metrics step.

Every program, the Flux one and each port, takes its workload size as its first
argument (Flux reads it after `--`), and without one runs at the size the suite was
written with. The harness runs each benchmark at one of two sizes, listed in
`xtask/src/bench/table.rs`, as nofib's fast and slow modes do:

- the smoke size, by default: the VM takes 0.5–2.5 s, so a whole group stays short;
- the full size, with `--full`: the native binary takes 0.1–2 s, so process startup is
  a small part of what is timed. The VM takes minutes at these sizes, and `--no-vm`
  leaves it out.

| Benchmark | Size means | Smoke | Full |
|:---|:---|---:|---:|
| `binarytrees` | maximum tree depth | 12 | 21 |
| `cfold` | expression depth | 16 | 20 |
| `deriv` | derivative steps | 8 | 10 |
| `nqueens` | board size | 11 | 13 |
| `qsort` | n rounds of sorting arrays of length 0 to n−1 | 48 | 96 |
| `rbtree_del`, `rbtree_ck`, `rbtree`, `rbtree2` | keys inserted | 50,000 | 1,000,000 |
| `nbody` | simulation steps | 20,000 | 250,000 |
| `tak` | `n` in `tak(n, 2n/3, n/3)` | 27 | 33 |
| `sfib` | loop iterations | 5,000,000 | 200,000,000 |
| `rbtree_poly` | keys inserted | 50,000 | 1,000,000 |
| `lookup` | searches of a list of 1,000,000 | 3 | 200 |
| `pyth` | the largest perimeter | 800 | 4,000 |
| `hamming` | times the list is built | 20 | 1,000 |
| `exp3_8` | rounds of 3^8 | 200 | 15,000 |
| `clausify` | formulas put in clausal form | 10 | 1,000 |
| `lambda` | products of two Church numerals | 40 | 4,000 |
| `life` | generations of a 48 × 48 board | 200 | 15,000 |
| `knights` | tours of an 8 × 8 board | 128 | 30,000 |
| `boyer` | proofs of the theorem | 4 | 400 |
| `constraints` | rounds of 6 to 8 queens with all five solvers | 2 | 350 |
| `fannkuch_redux` | `n`, the permutation length | 8 | 10 |
| `spectral_norm` | `n`, the matrix's size | 200 | 2,000 |
| `mandelbrot` | `n`, the image's width and height | 280 | 6,000 |
| `fasta` | `n`; the sequences are 2n, 3n and 5n long | 40,000 | 2,500,000 |
| `k_nucleotide` | the sequence's length | 20,000 | 1,000,000 |
| `countdown` | the counter's starting value | 2,000,000 | 20,000,000 |
| `iterator` | the range's upper end | 2,000,000 | 40,000,000 |
| `counter` | the state's starting value | 2,000,000 | 20,000,000 |
| `generator` | the tree's height | 17 | 23 |
| `triples` | `n`, the largest number and the target sum | 200 | 300 |
| `tree_explore` | the tree's height | 11 | 16 |
| `parsing_dollars` | lines of dollars in the input | 1,500 | 8,000 |
| `fibonacci_recursive` | `n` in `fib(n)` | 33 | 42 |
| `product_early` | products of [1000, …, 0] | 2,000 | 100,000 |
| `resume_nontail` | nesting depth of the resumes, each run 1000 times | 400 | 10,000 |
| `nqueens_choice` | board size | 10 | 12 |
| `handler_sieve` | `n`, the bound on the primes summed | 6,000 | 20,000 |
| `mstate` | the state's starting value | 200,000 | 300,000 |
| `rec_ack` | `n` in `ack(3, n)` | 6 | 10 |
| `rec_fib` | `n` in `fib(n)` | 28 | 36 |
| `rec_tak` | `n` in `tak(n, 20, 11)` | 25 | 32 |
| `rec_motzkin` | `n`, the Motzkin number's index | 16 | 20 |
| `rec_sudan` | times `S(2, 2, 2)` is computed | 30,000 | 1,000,000 |
| `rec_evenodd` | `n` in `even(n)` and `odd(n)` | 10,000 | 1,000,000 |
| `ping_pong` | round trips | 300,000 | 800,000 |
| `chameneos` | meetings in each of the two games | 50,000 | 200,000 |

```bash
cargo xtask bench core --full --no-vm   # native Flux against the other languages
```

Without `--runs`, hyperfine picks between 3 and 50 runs, as many as fit in its time
budget, so a short program gets enough samples and a long one isn't run for an hour.
`--warmup` defaults to 1. Other options are `--save-baseline`, `--no-readme`,
`--report-file <path>` and `--no-native`.

`--vms` also times two interpreters against their own native code: the Haskell program
under GHCi (`ghc -e`, which runs bytecode) and the Go program under
[yaegi](https://github.com/traefik/yaegi). yaegi must be on `PATH`:

```bash
go install github.com/traefik/yaegi/cmd/yaegi@latest
cargo xtask bench rbtree --vms
```

Both interpreters are slow on the larger workloads: yaegi takes minutes on `deriv` and
`nqueens`, and over ten on `binarytrees --full`.

## Results and baselines

A run writes hyperfine's JSON to `target/bench/<name>.json` and the report to
`target/bench/<name>.md` (`<name>_full` with `--full`). The report also replaces the
benchmark's block in this file, unless `--no-readme` is given. For each case it shows
mean, standard deviation, minimum, maximum, peak memory and instructions retired, and
the time as a multiple of the native Flux binary's. hyperfine reads the instruction count
from the CPU on Linux and macOS.

Baselines are kept per kind of machine, in `benchmarks/baselines/<os>-<arch>/` (for
example `macos-aarch64`, `linux-x86_64`). Against the baseline, the report gives each
case's now / baseline ratio, the Mann–Whitney U p-value over every run's time, and the
instructions ratio, then the geometric mean of the ratios. The VM counts from
`flux --metrics` are compared with the baseline's `<name>.metrics.tsv`. The comparison
never fails a run.

How to read it:

- Instruction counts move by well under 1% between runs of the same binary, and time
  moves by several percent. A change in time with no change in instructions is usually
  the machine, not the code.
- A p below 0.05 means the change is unlikely to be noise. With fewer than 4 runs a side
  it can't get that low. Across many cases, about one in twenty unchanged ones will dip
  below 0.05 by chance.
- The VM counts repeat exactly, except `compiler_allocs`, which moves by a few dozen.
- The timed runs leave out two variables a shell may set, so the terminal a run starts
  from doesn't change its result. `FLUX_VERIFY_EACH=1` would turn the checks on and the
  module cache off. VS Code's terminal sets `MallocNanoZone=0`, which turns off macOS's
  allocator for small blocks and adds about 9% to a compile's instructions.

Record a baseline on a quiet machine: on mains power, with Low Power Mode or power
saving off, and with other heavy programs closed. Then commit it:

```bash
cargo xtask bench all --save-baseline
```

## Profiling

```bash
cargo xtask bench cfold --profile vm       # the VM, from a `profiling` build of flux
cargo xtask bench cfold --profile native   # a native binary built with -g
```

samply records the run, saves it to `target/bench/<name>-<way>.profile.json.gz` and
opens it in the Firefox Profiler; `samply load <file>` opens it again. The `profiling`
Cargo profile is release with line tables, so the profile names the VM's Rust functions.
The Firefox Profiler's call tree, inverted, lists the hottest functions first. Its flame
graph view replaces the SVGs `cargo flamegraph` drew.

To profile a program outside `benchmarks/`, run samply on the same build:

```bash
cargo build --profile profiling --features llvm --bin flux
samply record target/profiling/flux path/to/program.flx
```

## Compile time

`cargo xtask bench compile` times compiling the benchmark programs rather than
running them. Each program and its direct-style twin is compiled with
`flux <program> --dump-cfg -O --no-cache` twice, plain and with `--verify-each`, in one
hyperfine run. `--no-cache` compiles the standard library on every run too, so each
figure includes it.

```bash
cargo xtask bench compile                    # every program
cargo xtask bench compile effects --runs 5   # a group or one benchmark
cargo xtask bench compile --save-baseline    # record benchmarks/baselines/<os>-<arch>/compile.json
```

The report, `target/bench/compile.md`, gives each program's time, peak memory and
instructions retired, and what `--verify-each` adds to its instructions. It ends with
the totals for both modes against the baseline, counted over the programs both runs
compiled. Judge a change by the instruction totals: time varies by several percent
between runs. A run of a group or one benchmark reads and writes
`compile_<target>.json`, so it never replaces the baseline of every program.

## Compiler microbenchmarks

`benches/` holds criterion benchmarks of the compiler's own code (lexer, parser, Aether,
HAMT and others). Save a baseline on the base branch and one on yours, then compare
them with critcmp:

```bash
cargo bench --bench lexer_bench -- --save-baseline main
git switch my-branch
cargo bench --bench lexer_bench -- --save-baseline branch
critcmp main branch
```

## Compiler phase times

`--stats-json <file>` writes the timings `--stats` prints as JSON, one record
per phase, so two builds can be compared by a tool instead of by eye. A VM run
records `parse`, `compile` and `execute`. A native run splits compiling into
the steps `--verbose` times: `parse`, `frontend`, `llvm_modules`, `support`,
`archive`, `link`, then `execute`. The file also holds the module and size
counts `--stats` shows, with `null` for a count the backend does not have.

```bash
# The first run fills the cache; `--no-cache` neither reads nor writes it.
./target/release/flux examples/guide/arithmetic.flx --native > /dev/null
./target/release/flux examples/guide/arithmetic.flx --native --no-cache --stats-json cold.json
./target/release/flux examples/guide/arithmetic.flx --native --stats-json warm.json
cargo xtask bench stats-diff cold.json warm.json
```

`stats-diff` prints each phase's time in both files and their ratio, then
any count that changed. Times are single runs, so a small difference is noise.

## Binary Trees

Sources:

- `benchmarks/flux/binarytrees.flx`
- `benchmarks/rust/binarytrees.rs`
- `benchmarks/haskell/binarytrees.hs`
- `benchmarks/ocaml/binarytrees.ml`
- `benchmarks/python/binarytrees.py`

Run each version directly:

```bash
cargo run --release --bin flux -- benchmarks/flux/binarytrees.flx
cargo run --release --features llvm --bin flux -- benchmarks/flux/binarytrees.flx --native
cargo run --release --bin binarytrees_rust
python3 benchmarks/python/binarytrees.py
runghc benchmarks/haskell/binarytrees.hs
ocaml benchmarks/ocaml/binarytrees.ml
```

For fairer Haskell and OCaml comparisons, compile them first:

```bash
ghc -O2 benchmarks/haskell/binarytrees.hs -o target/release/binarytrees_hs
ocamlopt -I +unix unix.cmxa -o target/release/binarytrees_ocaml benchmarks/ocaml/binarytrees.ml
./target/release/binarytrees_hs
./target/release/binarytrees_ocaml
```

Run the cross-language benchmark:

```bash
cargo xtask bench binarytrees
```

By default every language runs at depth 12; to run at depth 21 instead:

```bash
cargo xtask bench binarytrees --full
```

Useful options:

```bash
cargo xtask bench binarytrees --full --runs 3 --warmup 1
cargo xtask bench binarytrees --runs 30 --warmup 5
cargo xtask bench binarytrees --no-native
cargo xtask bench binarytrees --report-file reports/binarytrees_$(date +%F).md
```

Profile binarytrees specifically:

```bash
cargo xtask bench binarytrees --profile vm
cargo xtask bench binarytrees --full --profile native
```

Latest report:

<!-- binarytrees-report:start -->
# Binary Trees Benchmark Report

- Generated: 2027-01-02 13:21 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 12 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `binarytrees/flux` | 237.1 ms | 2.55 ms | 234.2 ms | 244.4 ms | 10.2 MiB | 4.11 G | 30.92× |
| `binarytrees/flux-native` | 7.67 ms | 3.66 ms | 6.24 ms | 26.4 ms | 1.9 MiB | 65.1 M | 1.00× |
| `binarytrees/rust` | 26.4 ms | 0.92 ms | 25.5 ms | 31.4 ms | 2.1 MiB | 478.8 M | 3.44× |
| `binarytrees/python` | 96.6 ms | 14.9 ms | 89.6 ms | 152.1 ms | 14.6 MiB | 1.32 G | 12.60× |
| `binarytrees/haskell` | 19.2 ms | 1.79 ms | 16.5 ms | 29.5 ms | 11.1 MiB | 81.5 M | 2.50× |
| `binarytrees/ocaml` | 8.62 ms | 4.14 ms | 6.73 ms | 36.2 ms | 3.0 MiB | 32.9 M | 1.12× |
| `binarytrees/erlang` | 134.6 ms | 10.4 ms | 124.4 ms | 166.8 ms | 60.7 MiB | 1.55 G | 17.56× |
| `binarytrees/elixir` | 395.8 ms | 38.8 ms | 343.2 ms | 449.7 ms | 67.9 MiB | 2.56 G | 51.61× |
| `binarytrees/go` | 13.1 ms | 7.43 ms | 10.6 ms | 54.9 ms | 9.7 MiB | 162.3 M | 1.71× |

VM / native: 30.92×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/binarytrees.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `binarytrees/flux` | 237.1 ms | 312.8 ms | 0.758× | 0.000 | faster | 0.4483× |
| `binarytrees/flux-native` | 7.67 ms | 3.35 ms | 2.289× | 0.000 | slower | 1.0161× |
| `binarytrees/rust` | 26.4 ms | 13.1 ms | 2.017× | 0.000 | slower | 1.2168× |
| `binarytrees/python` | 96.6 ms | 95.1 ms | 1.016× | 0.000 | slower | 0.5579× |
| `binarytrees/haskell` | 19.2 ms | 16.4 ms | 1.174× | 0.000 | slower | 0.9810× |
| `binarytrees/ocaml` | 8.62 ms | 5.28 ms | 1.633× | 0.000 | slower | 0.9617× |
| `binarytrees/erlang` | 134.6 ms | 75.9 ms | 1.773× | 0.000 | slower | 0.9857× |
| `binarytrees/elixir` | 395.8 ms | 140.8 ms | 2.811× | 0.000 | slower | 1.0364× |
| `binarytrees/go` | 13.1 ms | 7.87 ms | 1.667× | 0.000 | slower | 1.0115× |

Geomean of now / baseline: 1.566×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 41 | 50 | -18.00% |
| `aether_dups` | 4 | 5 | -20.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12226 | 6393 | +91.24% |
| `compiler_allocs` | 2104540 | 1951226 | +7.86% |
| `core_size` | 498 | 510 | -2.35% |
| `core_unsolved_types` | 7 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 675664 | 10860613 | -93.78% |
| `vm_instructions` | 19662514 | 19666202 | -0.02% |
<!-- binarytrees-report:end -->

## Constant Folding

Sources:

- `benchmarks/flux/cfold.flx`
- `benchmarks/rust/cfold.rs`
- `benchmarks/haskell/cfold.hs`
- `benchmarks/ocaml/cfold.ml`
- `benchmarks/python/cfold.py`

Run each version directly:

```bash
cargo run --release --bin flux -- benchmarks/flux/cfold.flx
cargo run --release --features llvm --bin flux -- benchmarks/flux/cfold.flx --native
cargo run --release --bin cfold_rust
python3 benchmarks/python/cfold.py
runghc benchmarks/haskell/cfold.hs
ocaml benchmarks/ocaml/cfold.ml
```

For fairer Haskell and OCaml comparisons, compile them first:

```bash
ghc -O2 benchmarks/haskell/cfold.hs -o target/release/cfold_hs
ocamlopt -o target/release/cfold_ocaml benchmarks/ocaml/cfold.ml
./target/release/cfold_hs
./target/release/cfold_ocaml
```

Run the cross-language benchmark:

```bash
cargo xtask bench cfold
```

Profile the Flux implementation:

```bash
cargo xtask bench cfold --profile vm
cargo xtask bench cfold --profile native
```

Latest report:

<!-- cfold-report:start -->
# Constant Folding Benchmark Report

- Generated: 2027-01-02 13:22 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 16 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `cfold/flux` | 247.3 ms | 3.08 ms | 244.0 ms | 253.3 ms | 48.3 MiB | 4.22 G | 21.57× |
| `cfold/flux-native` | 11.5 ms | 2.74 ms | 9.90 ms | 29.3 ms | 11.1 MiB | 87.3 M | 1.00× |
| `cfold/rust` | 37.0 ms | 19.5 ms | 31.5 ms | 168.4 ms | 32.7 MiB | 430.1 M | 3.22× |
| `cfold/python` | 162.2 ms | 28.9 ms | 146.0 ms | 260.1 ms | 48.9 MiB | 2.00 G | 14.15× |
| `cfold/haskell` | 35.4 ms | 11.8 ms | 29.9 ms | 96.2 ms | 19.1 MiB | 245.4 M | 3.09× |
| `cfold/ocaml` | 25.9 ms | 21.8 ms | 16.7 ms | 146.4 ms | 15.9 MiB | 169.7 M | 2.26× |
| `cfold/erlang` | 175.5 ms | 25.4 ms | 143.9 ms | 234.7 ms | 107.3 MiB | 1.68 G | 15.31× |
| `cfold/elixir` | 384.2 ms | 27.6 ms | 361.7 ms | 444.9 ms | 112.9 MiB | 2.72 G | 33.52× |
| `cfold/go` | 26.5 ms | 6.48 ms | 23.7 ms | 70.0 ms | 31.0 MiB | 515.1 M | 2.31× |

VM / native: 21.57×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/cfold.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `cfold/flux` | 247.3 ms | 343.4 ms | 0.720× | 0.000 | faster | 0.4123× |
| `cfold/flux-native` | 11.5 ms | 5.97 ms | 1.921× | 0.000 | slower | 1.0288× |
| `cfold/rust` | 37.0 ms | 15.7 ms | 2.356× | 0.000 | slower | 1.2418× |
| `cfold/python` | 162.2 ms | 158.3 ms | 1.025× | 0.007 | slower | 0.5733× |
| `cfold/haskell` | 35.4 ms | 16.3 ms | 2.167× | 0.000 | slower | 0.9964× |
| `cfold/ocaml` | 25.9 ms | 8.92 ms | 2.906× | 0.000 | slower | 1.0304× |
| `cfold/erlang` | 175.5 ms | 90.0 ms | 1.950× | 0.000 | slower | 0.9570× |
| `cfold/elixir` | 384.2 ms | 143.0 ms | 2.686× | 0.000 | slower | 1.0251× |
| `cfold/go` | 26.5 ms | 15.4 ms | 1.726× | 0.000 | slower | 0.9885× |

Geomean of now / baseline: 1.792×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 66 | 72 | -8.33% |
| `aether_dups` | 26 | 27 | -3.70% |
| `aether_reuses` | 10 | 10 | +0.00% |
| `bytecode_bytes` | 12834 | 6994 | +83.50% |
| `compiler_allocs` | 2129724 | 1972710 | +7.96% |
| `core_size` | 572 | 584 | -2.05% |
| `core_unsolved_types` | 47 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 864435 | 14478427 | -94.03% |
| `vm_instructions` | 18880632 | 18921444 | -0.22% |
<!-- cfold-report:end -->

## Symbolic Differentiation

Sources:

- `benchmarks/flux/deriv.flx`
- `benchmarks/rust/deriv.rs`
- `benchmarks/haskell/deriv.hs`
- `benchmarks/ocaml/deriv.ml`
- `benchmarks/python/deriv.py`

Run each version directly:

```bash
cargo run --release --bin flux -- benchmarks/flux/deriv.flx
cargo run --release --features llvm --bin flux -- benchmarks/flux/deriv.flx --native
cargo run --release --bin deriv_rust
python3 benchmarks/python/deriv.py
runghc benchmarks/haskell/deriv.hs
ocaml benchmarks/ocaml/deriv.ml
```

For fairer Haskell and OCaml comparisons, compile them first:

```bash
ghc -O2 benchmarks/haskell/deriv.hs -o target/release/deriv_hs
ocamlopt -o target/release/deriv_ocaml benchmarks/ocaml/deriv.ml
./target/release/deriv_hs
./target/release/deriv_ocaml
```

Run the cross-language benchmark:

```bash
cargo xtask bench deriv
```

Profile the Flux implementation:

```bash
cargo xtask bench deriv --profile vm
cargo xtask bench deriv --profile native
```

Latest report:

<!-- deriv-report:start -->
# Symbolic Differentiation Benchmark Report

- Generated: 2027-01-02 13:22 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 8 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `deriv/flux` | 438.4 ms | 9.16 ms | 432.8 ms | 456.9 ms | 39.8 MiB | 7.02 G | 19.99× |
| `deriv/flux-native` | 21.9 ms | 19.3 ms | 14.9 ms | 135.0 ms | 12.1 MiB | 180.9 M | 1.00× |
| `deriv/rust` | 42.0 ms | 6.65 ms | 38.5 ms | 84.4 ms | 29.4 MiB | 572.5 M | 1.92× |
| `deriv/python` | 226.5 ms | 8.13 ms | 222.6 ms | 250.7 ms | 42.2 MiB | 3.19 G | 10.33× |
| `deriv/haskell` | 45.0 ms | 1.64 ms | 42.1 ms | 53.2 ms | 26.0 MiB | 375.4 M | 2.05× |
| `deriv/ocaml` | 20.0 ms | 1.57 ms | 18.3 ms | 26.5 ms | 11.5 MiB | 223.2 M | 0.91× |
| `deriv/erlang` | 153.7 ms | 16.2 ms | 140.7 ms | 212.2 ms | 108.4 MiB | 1.74 G | 7.01× |
| `deriv/elixir` | 398.2 ms | 33.3 ms | 366.2 ms | 457.3 ms | 114.4 MiB | 2.74 G | 18.16× |
| `deriv/go` | 29.1 ms | 11.1 ms | 23.3 ms | 76.9 ms | 22.8 MiB | 582.2 M | 1.33× |

VM / native: 19.99×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/deriv.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `deriv/flux` | 438.4 ms | 652.4 ms | 0.672× | 0.014 | faster | 0.3845× |
| `deriv/flux-native` | 21.9 ms | 7.82 ms | 2.803× | 0.000 | slower | 1.0175× |
| `deriv/rust` | 42.0 ms | 19.0 ms | 2.216× | 0.000 | slower | 1.2049× |
| `deriv/python` | 226.5 ms | 247.7 ms | 0.915× | 0.001 | faster | 0.5608× |
| `deriv/haskell` | 45.0 ms | 28.4 ms | 1.582× | 0.000 | slower | 0.9994× |
| `deriv/ocaml` | 20.0 ms | 10.4 ms | 1.923× | 0.000 | slower | 1.0196× |
| `deriv/erlang` | 153.7 ms | 86.8 ms | 1.771× | 0.000 | slower | 0.9718× |
| `deriv/elixir` | 398.2 ms | 144.8 ms | 2.750× | 0.000 | slower | 1.0184× |
| `deriv/go` | 29.1 ms | 15.1 ms | 1.930× | 0.000 | slower | 1.0068× |

Geomean of now / baseline: 1.684×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 72 | 79 | -8.86% |
| `aether_dups` | 38 | 39 | -2.56% |
| `aether_reuses` | 18 | 18 | +0.00% |
| `bytecode_bytes` | 13545 | 7733 | +75.16% |
| `compiler_allocs` | 2179601 | 2022997 | +7.74% |
| `core_size` | 910 | 922 | -1.30% |
| `core_unsolved_types` | 88 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 863541 | 27176199 | -96.82% |
| `vm_instructions` | 33532657 | 33582436 | -0.15% |
<!-- deriv-report:end -->

## N-Queens

Sources:

- `benchmarks/flux/nqueens.flx`
- `benchmarks/rust/nqueens.rs`
- `benchmarks/haskell/nqueens.hs`
- `benchmarks/ocaml/nqueens.ml`
- `benchmarks/python/nqueens.py`

Run each version directly:

```bash
cargo run --release --bin flux -- benchmarks/flux/nqueens.flx
cargo run --release --features llvm --bin flux -- benchmarks/flux/nqueens.flx --native
cargo run --release --bin nqueens_rust
python3 benchmarks/python/nqueens.py
runghc benchmarks/haskell/nqueens.hs
ocaml benchmarks/ocaml/nqueens.ml
```

For fairer Haskell and OCaml comparisons, compile them first:

```bash
ghc -O2 benchmarks/haskell/nqueens.hs -o target/release/nqueens_hs
ocamlopt -o target/release/nqueens_ocaml benchmarks/ocaml/nqueens.ml
./target/release/nqueens_hs
./target/release/nqueens_ocaml
```

Run the cross-language benchmark:

```bash
cargo xtask bench nqueens
```

Profile the Flux implementation:

```bash
cargo xtask bench nqueens --profile vm
cargo xtask bench nqueens --profile native
```

Latest report:

<!-- nqueens-report:start -->
# N-Queens Benchmark Report

- Generated: 2027-01-02 13:23 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 11 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `nqueens/flux` | 1.486 s | 31.9 ms | 1.467 s | 1.523 s | 8.8 MiB | 28.60 G | 64.35× |
| `nqueens/flux-native` | 23.1 ms | 6.09 ms | 20.6 ms | 53.2 ms | 1.7 MiB | 182.1 M | 1.00× |
| `nqueens/rust` | 20.5 ms | 2.69 ms | 19.4 ms | 38.5 ms | 1.6 MiB | 163.3 M | 0.89× |
| `nqueens/python` | 457.2 ms | 24.6 ms | 438.6 ms | 491.3 ms | 13.6 MiB | 7.15 G | 19.80× |
| `nqueens/haskell` | 38.5 ms | 11.6 ms | 30.9 ms | 108.7 ms | 11.1 MiB | 255.3 M | 1.67× |
| `nqueens/ocaml` | 22.2 ms | 3.73 ms | 20.5 ms | 43.2 ms | 4.3 MiB | 176.5 M | 0.96× |
| `nqueens/erlang` | 155.7 ms | 16.1 ms | 137.0 ms | 193.6 ms | 60.1 MiB | 1.73 G | 6.74× |
| `nqueens/elixir` | 404.4 ms | 26.5 ms | 359.5 ms | 436.8 ms | 67.4 MiB | 2.73 G | 17.51× |
| `nqueens/go` | 20.9 ms | 10.1 ms | 18.2 ms | 84.6 ms | 4.0 MiB | 121.9 M | 0.91× |

VM / native: 64.35×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/nqueens.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `nqueens/flux` | 1.486 s | 1.952 s | 0.762× | 0.081 | within noise | 0.4574× |
| `nqueens/flux-native` | 23.1 ms | 13.0 ms | 1.774× | 0.000 | slower | 1.1078× |
| `nqueens/rust` | 20.5 ms | 12.3 ms | 1.665× | 0.000 | slower | 1.1189× |
| `nqueens/python` | 457.2 ms | 509.7 ms | 0.897× | 0.008 | faster | 0.4899× |
| `nqueens/haskell` | 38.5 ms | 28.3 ms | 1.361× | 0.000 | slower | 0.9961× |
| `nqueens/ocaml` | 22.2 ms | 14.0 ms | 1.582× | 0.000 | slower | 1.0148× |
| `nqueens/erlang` | 155.7 ms | 87.9 ms | 1.771× | 0.000 | slower | 0.9683× |
| `nqueens/elixir` | 404.4 ms | 145.2 ms | 2.786× | 0.000 | slower | 1.0182× |
| `nqueens/go` | 20.9 ms | 12.4 ms | 1.682× | 0.000 | slower | 1.0149× |

Geomean of now / baseline: 1.489×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 35 | 41 | -14.63% |
| `aether_dups` | 4 | 5 | -20.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12094 | 6251 | +93.47% |
| `compiler_allocs` | 2074484 | 1915684 | +8.29% |
| `core_size` | 364 | 376 | -3.19% |
| `core_unsolved_types` | 5 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 167906 | 58838774 | -99.71% |
| `vm_instructions` | 154356201 | 160535230 | -3.85% |
<!-- nqueens-report:end -->

## Quicksort

The ports don't all run the same algorithm, so compare their times with care:

- Flux, Rust, OCaml, Haskell and Python sort one array in place, with a Lomuto
  partition and a median-of-three pivot. Flux has no mutable arrays: each swap is two
  `Array.update` calls, which change the array in place because nothing else refers
  to it.
- Go, Erlang and Elixir take the first element as the pivot and build new arrays or
  lists for each side. Go copies the accumulator for every element it adds, so each
  partition takes time quadratic in its length.

Sources:

- `benchmarks/flux/qsort.flx`
- `benchmarks/rust/qsort.rs`
- `benchmarks/haskell/qsort.hs`
- `benchmarks/ocaml/qsort.ml`
- `benchmarks/python/qsort.py`

Run each version directly:

```bash
cargo run --release --bin flux -- benchmarks/flux/qsort.flx
cargo run --release --features llvm --bin flux -- benchmarks/flux/qsort.flx --native
cargo run --release --bin qsort_rust
python3 benchmarks/python/qsort.py
runghc benchmarks/haskell/qsort.hs
ocaml benchmarks/ocaml/qsort.ml
```

For fairer Haskell and OCaml comparisons, compile them first:

```bash
ghc -O2 benchmarks/haskell/qsort.hs -o target/release/qsort_hs
ocamlopt -o target/release/qsort_ocaml benchmarks/ocaml/qsort.ml
./target/release/qsort_hs
./target/release/qsort_ocaml
```

Run the cross-language benchmark:

```bash
cargo xtask bench qsort
```

Profile the Flux implementation:

```bash
cargo xtask bench qsort --profile vm
cargo xtask bench qsort --profile native
```

Latest report:

<!-- qsort-report:start -->
# Quicksort Benchmark Report

- Generated: 2027-01-02 13:23 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 48 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `qsort/flux` | 256.4 ms | 7.13 ms | 251.2 ms | 276.0 ms | 9.1 MiB | 4.44 G | 34.72× |
| `qsort/flux-native` | 7.39 ms | 4.18 ms | 6.29 ms | 35.7 ms | 1.7 MiB | 75.7 M | 1.00× |
| `qsort/rust` | 3.29 ms | 0.26 ms | 2.97 ms | 4.04 ms | 1.7 MiB | 19.7 M | 0.44× |
| `qsort/python` | 48.3 ms | 11.4 ms | 41.6 ms | 87.7 ms | 13.7 MiB | 503.8 M | 6.54× |
| `qsort/haskell` | 19.3 ms | 4.67 ms | 15.9 ms | 42.9 ms | 11.0 MiB | 82.6 M | 2.61× |
| `qsort/ocaml` | 7.75 ms | 6.23 ms | 6.30 ms | 50.4 ms | 2.7 MiB | 74.5 M | 1.05× |
| `qsort/erlang` | 132.8 ms | 31.1 ms | 114.7 ms | 268.9 ms | 60.1 MiB | 1.47 G | 17.98× |
| `qsort/elixir` | 379.6 ms | 40.5 ms | 328.3 ms | 450.1 ms | 67.1 MiB | 2.50 G | 51.40× |
| `qsort/go` | 14.0 ms | 3.00 ms | 11.7 ms | 27.4 ms | 10.4 MiB | 135.8 M | 1.89× |

VM / native: 34.72×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/qsort.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `qsort/flux` | 256.4 ms | 320.9 ms | 0.799× | 0.000 | faster | 0.4832× |
| `qsort/flux-native` | 7.39 ms | 4.50 ms | 1.643× | 0.000 | slower | 0.7909× |
| `qsort/rust` | 3.29 ms | 1.37 ms | 2.400× | 0.000 | slower | 1.0939× |
| `qsort/python` | 48.3 ms | 36.8 ms | 1.312× | 0.000 | slower | 0.6477× |
| `qsort/haskell` | 19.3 ms | 16.4 ms | 1.179× | 0.000 | slower | 0.9787× |
| `qsort/ocaml` | 7.75 ms | 3.57 ms | 2.169× | 0.000 | slower | 1.0449× |
| `qsort/erlang` | 132.8 ms | 73.4 ms | 1.808× | 0.000 | slower | 0.9691× |
| `qsort/elixir` | 379.6 ms | 131.0 ms | 2.897× | 0.000 | slower | 1.0332× |
| `qsort/go` | 14.0 ms | 7.56 ms | 1.846× | 0.000 | slower | 1.0157× |

Geomean of now / baseline: 1.672×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 56 | 62 | -9.68% |
| `aether_dups` | 3 | 4 | -25.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12819 | 6839 | +87.44% |
| `compiler_allocs` | 2147022 | 1982991 | +8.27% |
| `core_size` | 812 | 824 | -1.46% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 1350360 | 10258289 | -86.84% |
| `vm_instructions` | 18170983 | 18647648 | -2.56% |
<!-- qsort-report:end -->

## Red-Black Tree

Sources:

- `benchmarks/flux/rbtree_ck.flx`
- `benchmarks/rust/rbtree_ck.rs`
- `benchmarks/haskell/rbtree-ck.hs`
- `benchmarks/ocaml/rbtree_ck.ml`
- `benchmarks/python/rbtree_ck.py`

Run each version directly:

```bash
cargo run --release --bin flux -- benchmarks/flux/rbtree_ck.flx
cargo run --release --features llvm --bin flux -- benchmarks/flux/rbtree_ck.flx --native
cargo run --release --bin rbtree_ck_rust
python3 benchmarks/python/rbtree_ck.py
runghc benchmarks/haskell/rbtree-ck.hs
ocaml benchmarks/ocaml/rbtree_ck.ml
```

For fairer Haskell and OCaml comparisons, compile them first:

```bash
ghc -O2 benchmarks/haskell/rbtree-ck.hs -o target/release/rbtree_ck_hs
ocamlopt -o target/release/rbtree_ck_ocaml benchmarks/ocaml/rbtree_ck.ml
./target/release/rbtree_ck_hs
./target/release/rbtree_ck_ocaml
```

Run the cross-language benchmark:

```bash
cargo xtask bench rbtree_ck
```

Profile the Flux implementation:

```bash
cargo xtask bench rbtree_ck --profile vm
cargo xtask bench rbtree_ck --profile native
```

Latest report:

<!-- rbtree-ck-report:start -->
# Red-Black Tree Benchmark Report

- Generated: 2027-01-02 13:25 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree_ck/flux` | 1.006 s | 2.48 ms | 1.004 s | 1.009 s | 16.7 MiB | 16.39 G | 71.91× |
| `rbtree_ck/flux-native` | 14.0 ms | 3.76 ms | 12.3 ms | 36.3 ms | 4.3 MiB | 178.5 M | 1.00× |
| `rbtree_ck/rust` | 45.2 ms | 1.86 ms | 44.1 ms | 56.8 ms | 8.5 MiB | 792.8 M | 3.23× |
| `rbtree_ck/python` | 218.8 ms | 2.23 ms | 216.4 ms | 223.2 ms | 20.1 MiB | 3.31 G | 15.64× |
| `rbtree_ck/haskell` | 27.8 ms | 5.56 ms | 21.4 ms | 39.9 ms | 15.9 MiB | 197.9 M | 1.99× |
| `rbtree_ck/ocaml` | 15.0 ms | 7.91 ms | 11.3 ms | 60.7 ms | 6.7 MiB | 112.7 M | 1.07× |
| `rbtree_ck/erlang` | 144.9 ms | 23.5 ms | 119.4 ms | 196.5 ms | 69.0 MiB | 1.54 G | 10.35× |
| `rbtree_ck/elixir` | 364.2 ms | 9.05 ms | 353.2 ms | 380.9 ms | 76.0 MiB | 2.60 G | 26.03× |
| `rbtree_ck/go` | 34.6 ms | 2.71 ms | 32.7 ms | 51.4 ms | 11.6 MiB | 691.8 M | 2.47× |

VM / native: 71.91×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rbtree_ck.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rbtree_ck/flux` | 1.006 s | 1.389 s | 0.724× | 0.081 | within noise | 0.4289× |
| `rbtree_ck/flux-native` | 14.0 ms | 6.70 ms | 2.089× | 0.000 | slower | 1.0021× |
| `rbtree_ck/rust` | 45.2 ms | 21.2 ms | 2.133× | 0.000 | slower | 1.3235× |
| `rbtree_ck/python` | 218.8 ms | 224.4 ms | 0.975× | 0.000 | faster | 0.5722× |
| `rbtree_ck/haskell` | 27.8 ms | 15.7 ms | 1.767× | 0.000 | slower | 0.9953× |
| `rbtree_ck/ocaml` | 15.0 ms | 5.78 ms | 2.599× | 0.000 | slower | 1.0305× |
| `rbtree_ck/erlang` | 144.9 ms | 78.9 ms | 1.835× | 0.000 | slower | 0.9410× |
| `rbtree_ck/elixir` | 364.2 ms | 135.6 ms | 2.687× | 0.000 | slower | 1.0328× |
| `rbtree_ck/go` | 34.6 ms | 22.4 ms | 1.548× | 0.000 | slower | 1.0359× |

Geomean of now / baseline: 1.686×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 59 | 65 | -9.23% |
| `aether_dups` | 39 | 44 | -11.36% |
| `aether_reuses` | 19 | 19 | +0.00% |
| `bytecode_bytes` | 13625 | 7782 | +75.08% |
| `compiler_allocs` | 2156258 | 1996428 | +8.01% |
| `core_size` | 630 | 645 | -2.33% |
| `core_unsolved_types` | 48 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 2900007 | 55638540 | -94.79% |
| `vm_instructions` | 74094562 | 74142720 | -0.06% |
<!-- rbtree-ck-report:end -->

## Red-Black Tree

Sources:

- `benchmarks/flux/rbtree.flx`
- `benchmarks/rust/rbtree.rs`
- `benchmarks/haskell/rbtree.hs`
- `benchmarks/ocaml/rbtree.ml`
- `benchmarks/python/rbtree.py`

Run the cross-language benchmark:

```bash
cargo xtask bench rbtree
```

Latest report:

<!-- rbtree-report:start -->
# Red-Black Tree Insert Benchmark Report

- Generated: 2027-01-02 13:26 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree/flux` | 1.019 s | 8.95 ms | 1.010 s | 1.028 s | 16.7 MiB | 16.42 G | 74.09× |
| `rbtree/flux-native` | 13.7 ms | 4.09 ms | 12.3 ms | 39.7 ms | 4.3 MiB | 178.6 M | 1.00× |
| `rbtree/rust` | 47.4 ms | 4.36 ms | 45.0 ms | 72.1 ms | 8.6 MiB | 817.8 M | 3.45× |
| `rbtree/python` | 211.5 ms | 5.20 ms | 208.1 ms | 225.3 ms | 20.0 MiB | 3.21 G | 15.39× |
| `rbtree/haskell` | 25.1 ms | 4.66 ms | 20.9 ms | 37.2 ms | 16.0 MiB | 199.1 M | 1.83× |
| `rbtree/ocaml` | 10.6 ms | 0.50 ms | 10.1 ms | 12.2 ms | 6.7 MiB | 112.1 M | 0.77× |
| `rbtree/erlang` | 130.1 ms | 5.36 ms | 121.7 ms | 139.6 ms | 69.0 MiB | 1.59 G | 9.46× |
| `rbtree/elixir` | 367.9 ms | 29.4 ms | 346.8 ms | 438.7 ms | 75.8 MiB | 2.55 G | 26.77× |
| `rbtree/go` | 34.4 ms | 1.83 ms | 32.7 ms | 43.1 ms | 11.5 MiB | 692.9 M | 2.50× |

VM / native: 74.09×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rbtree.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rbtree/flux` | 1.019 s | 1.384 s | 0.736× | 0.081 | within noise | 0.4293× |
| `rbtree/flux-native` | 13.7 ms | 6.69 ms | 2.055× | 0.000 | slower | 1.0019× |
| `rbtree/rust` | 47.4 ms | 21.3 ms | 2.222× | 0.000 | slower | 1.3266× |
| `rbtree/python` | 211.5 ms | 216.7 ms | 0.976× | 0.002 | faster | 0.5769× |
| `rbtree/haskell` | 25.1 ms | 15.9 ms | 1.580× | 0.000 | slower | 0.9929× |
| `rbtree/ocaml` | 10.6 ms | 5.71 ms | 1.863× | 0.000 | slower | 1.0289× |
| `rbtree/erlang` | 130.1 ms | 79.1 ms | 1.645× | 0.000 | slower | 0.9724× |
| `rbtree/elixir` | 367.9 ms | 135.7 ms | 2.710× | 0.000 | slower | 1.0118× |
| `rbtree/go` | 34.4 ms | 22.3 ms | 1.539× | 0.000 | slower | 1.0423× |

Geomean of now / baseline: 1.594×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 61 | 67 | -8.96% |
| `aether_dups` | 39 | 44 | -11.36% |
| `aether_reuses` | 19 | 19 | +0.00% |
| `bytecode_bytes` | 13619 | 7776 | +75.14% |
| `compiler_allocs` | 2155440 | 1996172 | +7.98% |
| `core_size` | 632 | 647 | -2.32% |
| `core_unsolved_types` | 48 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 2900007 | 55638540 | -94.79% |
| `vm_instructions` | 74294562 | 74342720 | -0.06% |
<!-- rbtree-report:end -->

## Red-Black Tree 2

Sources:

- `benchmarks/flux/rbtree2.flx`
- `benchmarks/rust/rbtree2.rs`
- `benchmarks/haskell/rbtree2.hs`
- `benchmarks/ocaml/rbtree2.ml`
- `benchmarks/python/rbtree2.py`

Run the cross-language benchmark:

```bash
cargo xtask bench rbtree2
```

Latest report:

<!-- rbtree2-report:start -->
# Red-Black Tree Insert BigInt Benchmark Report

- Generated: 2027-01-02 13:26 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree2/flux` | 1.010 s | 4.83 ms | 1.005 s | 1.015 s | 16.7 MiB | 16.42 G | 76.29× |
| `rbtree2/flux-native` | 13.2 ms | 2.22 ms | 12.2 ms | 25.3 ms | 4.3 MiB | 178.6 M | 1.00× |
| `rbtree2/rust` | 50.2 ms | 4.97 ms | 47.9 ms | 70.3 ms | 11.6 MiB | 842.9 M | 3.79× |
| `rbtree2/python` | 222.9 ms | 21.1 ms | 209.9 ms | 278.5 ms | 20.1 MiB | 3.21 G | 16.84× |
| `rbtree2/haskell` | 33.1 ms | 6.22 ms | 21.5 ms | 40.5 ms | 16.0 MiB | 243.7 M | 2.50× |
| `rbtree2/ocaml` | 12.6 ms | 2.40 ms | 10.7 ms | 26.4 ms | 6.7 MiB | 112.6 M | 0.95× |
| `rbtree2/erlang` | 141.1 ms | 11.9 ms | 130.2 ms | 182.5 ms | 68.9 MiB | 1.56 G | 10.66× |
| `rbtree2/elixir` | 388.4 ms | 24.8 ms | 361.7 ms | 430.4 ms | 76.1 MiB | 2.60 G | 29.35× |
| `rbtree2/go` | 34.8 ms | 4.17 ms | 32.6 ms | 59.8 ms | 11.5 MiB | 691.2 M | 2.63× |

VM / native: 76.29×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rbtree2.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rbtree2/flux` | 1.010 s | 1.408 s | 0.717× | 0.081 | within noise | 0.4292× |
| `rbtree2/flux-native` | 13.2 ms | 6.89 ms | 1.921× | 0.000 | slower | 1.0019× |
| `rbtree2/rust` | 50.2 ms | 22.2 ms | 2.256× | 0.000 | slower | 1.3316× |
| `rbtree2/python` | 222.9 ms | 217.9 ms | 1.023× | 0.104 | within noise | 0.5769× |
| `rbtree2/haskell` | 33.1 ms | 15.8 ms | 2.096× | 0.000 | slower | 0.9961× |
| `rbtree2/ocaml` | 12.6 ms | 5.73 ms | 2.195× | 0.000 | slower | 1.0307× |
| `rbtree2/erlang` | 141.1 ms | 79.1 ms | 1.785× | 0.000 | slower | 0.9500× |
| `rbtree2/elixir` | 388.4 ms | 134.9 ms | 2.880× | 0.000 | slower | 1.0370× |
| `rbtree2/go` | 34.8 ms | 22.4 ms | 1.553× | 0.000 | slower | 1.0334× |

Geomean of now / baseline: 1.697×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 59 | 65 | -9.23% |
| `aether_dups` | 39 | 44 | -11.36% |
| `aether_reuses` | 19 | 19 | +0.00% |
| `bytecode_bytes` | 13633 | 7790 | +75.01% |
| `compiler_allocs` | 2157755 | 1997726 | +8.01% |
| `core_size` | 638 | 653 | -2.30% |
| `core_unsolved_types` | 48 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 2900007 | 55638540 | -94.79% |
| `vm_instructions` | 74294562 | 74342720 | -0.06% |
<!-- rbtree2-report:end -->

## Red-Black Tree Delete

Sources:

- `benchmarks/flux/rbtree_del.flx`
- `benchmarks/rust/rbtree_del.rs`
- `benchmarks/haskell/rbtree-del.hs`
- `benchmarks/ocaml/rbtree_del.ml`
- `benchmarks/python/rbtree_del.py`

Run the cross-language benchmark:

```bash
cargo xtask bench rbtree_del
```

Latest report:

<!-- rbtree-del-report:start -->
# Red-Black Tree Delete Benchmark Report

- Generated: 2027-01-02 13:24 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree_del/flux` | 971.2 ms | 9.28 ms | 963.4 ms | 981.5 ms | 15.1 MiB | 15.72 G | 57.70× |
| `rbtree_del/flux-native` | 16.8 ms | 2.89 ms | 15.5 ms | 35.5 ms | 3.7 MiB | 213.1 M | 1.00× |
| `rbtree_del/rust` | 54.7 ms | 2.27 ms | 50.5 ms | 65.7 ms | 10.8 MiB | 879.2 M | 3.25× |
| `rbtree_del/python` | 212.6 ms | 19.3 ms | 205.2 ms | 279.5 ms | 19.0 MiB | 3.08 G | 12.63× |
| `rbtree_del/haskell` | 32.2 ms | 1.23 ms | 29.7 ms | 35.2 ms | 15.0 MiB | 233.0 M | 1.91× |
| `rbtree_del/ocaml` | 13.4 ms | 1.04 ms | 12.5 ms | 19.0 ms | 6.7 MiB | 121.2 M | 0.80× |
| `rbtree_del/erlang` | 133.6 ms | 12.2 ms | 120.8 ms | 170.6 ms | 69.2 MiB | 1.58 G | 7.94× |
| `rbtree_del/elixir` | 372.7 ms | 17.1 ms | 354.9 ms | 403.8 ms | 76.3 MiB | 2.58 G | 22.14× |
| `rbtree_del/go` | 38.0 ms | 3.68 ms | 35.1 ms | 54.4 ms | 10.4 MiB | 699.9 M | 2.26× |

VM / native: 57.70×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rbtree_del.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rbtree_del/flux` | 971.2 ms | 1.306 s | 0.744× | 0.081 | within noise | 0.4283× |
| `rbtree_del/flux-native` | 16.8 ms | 8.63 ms | 1.951× | 0.000 | slower | 1.0175× |
| `rbtree_del/rust` | 54.7 ms | 25.8 ms | 2.124× | 0.000 | slower | 1.3296× |
| `rbtree_del/python` | 212.6 ms | 210.6 ms | 1.010× | 0.000 | slower | 0.5725× |
| `rbtree_del/haskell` | 32.2 ms | 15.8 ms | 2.036× | 0.000 | slower | 0.9954× |
| `rbtree_del/ocaml` | 13.4 ms | 6.47 ms | 2.072× | 0.000 | slower | 1.0288× |
| `rbtree_del/erlang` | 133.6 ms | 79.5 ms | 1.681× | 0.000 | slower | 0.9645× |
| `rbtree_del/elixir` | 372.7 ms | 136.0 ms | 2.741× | 0.000 | slower | 1.0229× |
| `rbtree_del/go` | 38.0 ms | 24.1 ms | 1.580× | 0.000 | slower | 1.0288× |

Geomean of now / baseline: 1.660×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 66 | 72 | -8.33% |
| `aether_dups` | 86 | 91 | -5.49% |
| `aether_reuses` | 18 | 18 | +0.00% |
| `bytecode_bytes` | 14774 | 8932 | +65.41% |
| `compiler_allocs` | 2224800 | 2065259 | +7.72% |
| `core_size` | 1038 | 1053 | -1.42% |
| `core_unsolved_types` | 102 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 2977307 | 52929076 | -94.37% |
| `vm_instructions` | 71429953 | 71478110 | -0.07% |
<!-- rbtree-del-report:end -->

## N-Body

The Benchmarks Game's n-body: the Sun and four planets, 50,000 steps of 0.01.
Each port prints the system's energy before and after, times 10^9 and rounded,
because Flux has no way to print a float to a fixed number of decimals. At 1,000
steps the energies are the Benchmarks Game's -0.169075164 and -0.169087605.

The Flux, Haskell, OCaml, Erlang and Elixir ports build new bodies each step. Each
body adds up the pull of the others in index order, which rounds exactly as the
usual loop over pairs does, so they print the same numbers as the Rust, Go and
Python ports, which update the bodies in place.

Sources:

- `benchmarks/flux/nbody.flx`
- `benchmarks/rust/nbody.rs`
- `benchmarks/haskell/nbody.hs`
- `benchmarks/ocaml/nbody.ml`
- `benchmarks/python/nbody.py`

Run the cross-language benchmark:

```bash
cargo xtask bench nbody
```

Latest report:

<!-- nbody-report:start -->
# N-Body Benchmark Report

- Generated: 2027-01-02 13:24 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 20000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `nbody/flux` | 577.5 ms | 1.54 ms | 576.5 ms | 580.3 ms | 9.2 MiB | 9.89 G | 100.64× |
| `nbody/flux-native` | 5.74 ms | 2.23 ms | 4.99 ms | 19.6 ms | 1.7 MiB | 61.9 M | 1.00× |
| `nbody/rust` | 3.86 ms | 1.83 ms | 2.99 ms | 13.3 ms | 1.5 MiB | 19.8 M | 0.67× |
| `nbody/python` | 100.8 ms | 1.03 ms | 99.3 ms | 103.4 ms | 14.1 MiB | 1.56 G | 17.57× |
| `nbody/haskell` | 18.7 ms | 2.44 ms | 16.6 ms | 35.2 ms | 11.0 MiB | 120.0 M | 3.26× |
| `nbody/ocaml` | 6.26 ms | 0.68 ms | 5.71 ms | 9.81 ms | 4.4 MiB | 59.8 M | 1.09× |
| `nbody/erlang` | 143.9 ms | 7.41 ms | 135.2 ms | 160.6 ms | 60.1 MiB | 1.76 G | 25.07× |
| `nbody/elixir` | 399.2 ms | 29.1 ms | 371.3 ms | 439.4 ms | 67.0 MiB | 2.76 G | 69.57× |
| `nbody/go` | 5.08 ms | 1.32 ms | 4.18 ms | 11.1 ms | 4.0 MiB | 34.3 M | 0.89× |

VM / native: 100.64×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/nbody.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `nbody/flux` | 577.5 ms | 674.1 ms | 0.857× | 0.020 | faster | 0.5368× |
| `nbody/flux-native` | 5.74 ms | 2.57 ms | 2.231× | 0.000 | slower | 1.0327× |
| `nbody/rust` | 3.86 ms | 1.43 ms | 2.690× | 0.000 | slower | 1.0854× |
| `nbody/python` | 100.8 ms | 111.8 ms | 0.902× | 0.000 | faster | 0.5457× |
| `nbody/haskell` | 18.7 ms | 15.9 ms | 1.177× | 0.000 | slower | 0.9865× |
| `nbody/ocaml` | 6.26 ms | 2.90 ms | 2.160× | 0.000 | slower | 1.0450× |
| `nbody/erlang` | 143.9 ms | 88.2 ms | 1.630× | 0.000 | slower | 0.9650× |
| `nbody/elixir` | 399.2 ms | 145.5 ms | 2.745× | 0.000 | slower | 1.0148× |
| `nbody/go` | 5.08 ms | 2.18 ms | 2.335× | 0.000 | slower | 1.0592× |

Geomean of now / baseline: 1.707×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 80 | 87 | -8.05% |
| `aether_dups` | 4 | 5 | -20.00% |
| `aether_reuses` | 3 | 3 | +0.00% |
| `bytecode_bytes` | 13356 | 7522 | +77.56% |
| `compiler_allocs` | 2215789 | 2053030 | +7.93% |
| `core_size` | 1041 | 1053 | -1.14% |
| `core_unsolved_types` | 27 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 721035 | 15463907 | -95.34% |
| `vm_instructions` | 42725638 | 42843846 | -0.28% |
<!-- nbody-report:end -->

## Takeuchi

`tak(30, 20, 10)`, from Koka's benchmark set. Almost all of its time goes to
calls, so it measures the cost of a call and return on each backend.

Sources:

- `benchmarks/flux/tak.flx`
- `benchmarks/rust/tak.rs`
- `benchmarks/haskell/tak.hs`
- `benchmarks/ocaml/tak.ml`
- `benchmarks/python/tak.py`

Run the cross-language benchmark:

```bash
cargo xtask bench tak
```

Latest report:

<!-- tak-report:start -->
# Takeuchi Benchmark Report

- Generated: 2027-01-02 13:25 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 27 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `tak/flux` | 1.130 s | 13.1 ms | 1.122 s | 1.145 s | 8.6 MiB | 22.09 G | 62.00× |
| `tak/flux-native` | 18.2 ms | 4.60 ms | 16.0 ms | 41.9 ms | 1.7 MiB | 251.9 M | 1.00× |
| `tak/rust` | 16.7 ms | 0.61 ms | 16.0 ms | 19.4 ms | 1.5 MiB | 262.3 M | 0.91× |
| `tak/python` | 420.4 ms | 6.73 ms | 414.3 ms | 432.8 ms | 13.5 MiB | 7.12 G | 23.07× |
| `tak/haskell` | 44.2 ms | 3.04 ms | 41.5 ms | 63.8 ms | 11.0 MiB | 317.8 M | 2.43× |
| `tak/ocaml` | 20.5 ms | 1.08 ms | 19.3 ms | 27.0 ms | 2.2 MiB | 347.8 M | 1.13× |
| `tak/erlang` | 157.4 ms | 16.4 ms | 139.3 ms | 205.5 ms | 60.1 MiB | 1.85 G | 8.64× |
| `tak/elixir` | 419.0 ms | 51.1 ms | 373.4 ms | 514.5 ms | 66.8 MiB | 2.86 G | 23.00× |
| `tak/go` | 22.5 ms | 5.46 ms | 19.9 ms | 47.9 ms | 4.0 MiB | 288.0 M | 1.24× |

VM / native: 62.00×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/tak.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `tak/flux` | 1.130 s | 1.188 s | 0.951× | 0.081 | within noise | 0.6088× |
| `tak/flux-native` | 18.2 ms | 8.95 ms | 2.036× | 0.000 | slower | 1.0069× |
| `tak/rust` | 16.7 ms | 9.05 ms | 1.841× | 0.000 | slower | 1.0063× |
| `tak/python` | 420.4 ms | 574.2 ms | 0.732× | 0.006 | faster | 0.4413× |
| `tak/haskell` | 44.2 ms | 28.4 ms | 1.558× | 0.000 | slower | 0.9944× |
| `tak/ocaml` | 20.5 ms | 12.0 ms | 1.712× | 0.000 | slower | 1.0075× |
| `tak/erlang` | 157.4 ms | 89.1 ms | 1.767× | 0.000 | slower | 0.9711× |
| `tak/elixir` | 419.0 ms | 148.0 ms | 2.830× | 0.000 | slower | 1.0244× |
| `tak/go` | 22.5 ms | 11.7 ms | 1.932× | 0.000 | slower | 1.0062× |

Geomean of now / baseline: 1.596×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 30 | 36 | -16.67% |
| `aether_dups` | 0 | 1 | -100.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 11952 | 6110 | +95.61% |
| `compiler_allocs` | 2062714 | 1904030 | +8.33% |
| `core_size` | 292 | 304 | -3.95% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 974 | 7917817 | -99.99% |
| `vm_instructions` | 126641240 | 130596819 | -3.03% |
<!-- tak-report:end -->

## Wrapping Fibonacci

Koka's `sfib`: 20,000,000 turns of a loop over two 32-bit ints, restarting when
the second passes 10^9. The ints wrap on overflow. Rust, Go and Haskell use 32-bit
types; Flux, Python, OCaml, Erlang and Elixir mask the result to 32 bits, so every
port prints the same number.

On the VM, an Int past 2^45 is stored on the heap, and `x1 * x2` often gets there,
so the VM time includes those allocations.

The restart call passes literals to `x1` and `x2`. Both are read as Ints, so
both are owned and the call is a jump; before 86d4297f they were borrowed,
and the native binary crashed with a stack overflow
([KI-148](../docs/known_issues.md#ki-148)).

Sources:

- `benchmarks/flux/sfib.flx`
- `benchmarks/rust/sfib.rs`
- `benchmarks/haskell/sfib.hs`
- `benchmarks/ocaml/sfib.ml`
- `benchmarks/python/sfib.py`

Run the cross-language benchmark:

```bash
cargo xtask bench sfib
```

Latest report:

<!-- sfib-report:start -->
# Wrapping Fibonacci Benchmark Report

- Generated: 2027-01-02 13:27 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 5000000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `sfib/flux` | 1.768 s | 8.37 ms | 1.762 s | 1.778 s | 8.7 MiB | 35.88 G | 207.08× |
| `sfib/flux-native` | 8.54 ms | 2.90 ms | 7.44 ms | 27.9 ms | 1.7 MiB | 94.9 M | 1.00× |
| `sfib/rust` | 9.99 ms | 3.16 ms | 8.80 ms | 31.3 ms | 1.6 MiB | 54.2 M | 1.17× |
| `sfib/python` | 528.9 ms | 8.95 ms | 519.6 ms | 541.9 ms | 13.5 MiB | 9.92 G | 61.93× |
| `sfib/haskell` | 22.0 ms | 6.81 ms | 16.3 ms | 55.7 ms | 11.0 MiB | 108.4 M | 2.58× |
| `sfib/ocaml` | 11.7 ms | 1.24 ms | 10.9 ms | 19.3 ms | 2.2 MiB | 138.3 M | 1.37× |
| `sfib/erlang` | 155.5 ms | 13.0 ms | 141.4 ms | 192.4 ms | 59.9 MiB | 1.88 G | 18.21× |
| `sfib/elixir` | 389.6 ms | 20.7 ms | 362.8 ms | 420.4 ms | 67.2 MiB | 2.85 G | 45.62× |
| `sfib/go` | 8.19 ms | 4.42 ms | 6.51 ms | 28.0 ms | 4.0 MiB | 78.7 M | 0.96× |

VM / native: 207.08×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/sfib.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `sfib/flux` | 1.768 s | 2.092 s | 0.845× | 0.081 | within noise | 0.5767× |
| `sfib/flux-native` | 8.54 ms | 4.32 ms | 1.976× | 0.000 | slower | 1.0166× |
| `sfib/rust` | 9.99 ms | 6.98 ms | 1.431× | 0.000 | slower | 1.0306× |
| `sfib/python` | 528.9 ms | 598.1 ms | 0.884× | 0.012 | faster | 0.5792× |
| `sfib/haskell` | 22.0 ms | 15.9 ms | 1.385× | 0.000 | slower | 0.9826× |
| `sfib/ocaml` | 11.7 ms | 5.63 ms | 2.081× | 0.000 | slower | 1.0195× |
| `sfib/erlang` | 155.5 ms | 88.7 ms | 1.754× | 0.000 | slower | 0.9705× |
| `sfib/elixir` | 389.6 ms | 148.5 ms | 2.624× | 0.000 | slower | 1.0108× |
| `sfib/go` | 8.19 ms | 3.97 ms | 2.061× | 0.000 | slower | 1.0221× |

Geomean of now / baseline: 1.570×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 30 | 36 | -16.67% |
| `aether_dups` | 0 | 1 | -100.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 11993 | 6150 | +95.01% |
| `compiler_allocs` | 2063547 | 1905075 | +8.32% |
| `core_size` | 295 | 307 | -3.91% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 969 | 27780750 | -100.00% |
| `vm_instructions` | 188892635 | 193890793 | -2.58% |
<!-- sfib-report:end -->

## Red-Black Tree with Ord Keys

Koka's `rbtree-poly`: n keys inserted in ascending order into a red-black tree, then a
fold with a closure that counts the values that are true. Koka's tree is polymorphic in
its values only, and its keys are ints. Here the keys are polymorphic too, so every
comparison goes through the `Ord` class: this is the suite's benchmark of a type class.

Each port uses its language's own way to order a key of any type: `Ord` in Haskell and
Rust, `cmp.Ordered` in Go, an implicit parameter in Koka, a function passed as an argument
in OCaml, and the built-in `<` in Python, Erlang and Elixir.

Sources:

- `benchmarks/flux/rbtree_poly.flx`
- `benchmarks/rust/rbtree_poly.rs`
- `benchmarks/go/rbtree_poly/main.go`
- `benchmarks/haskell/rbtree-poly.hs`
- `benchmarks/ocaml/rbtree_poly.ml`
- `benchmarks/koka/rbtree-poly.kk`
- `benchmarks/python/rbtree_poly.py`
- `benchmarks/erlang/rbtree_poly.erl`
- `benchmarks/elixir/rbtree_poly.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench rbtree_poly
```

Latest report:

<!-- rbtree-poly-report:start -->
# Red-Black Tree with Ord Keys Benchmark Report

- Generated: 2027-01-02 13:28 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree_poly/flux` | 904.1 ms | 0.54 ms | 903.5 ms | 904.6 ms | 16.8 MiB | 14.82 G | 40.11× |
| `rbtree_poly/flux-native` | 22.5 ms | 0.53 ms | 21.8 ms | 25.2 ms | 4.3 MiB | 311.8 M | 1.00× |
| `rbtree_poly/rust` | 40.6 ms | 0.61 ms | 39.7 ms | 43.9 ms | 4.7 MiB | 701.1 M | 1.80× |
| `rbtree_poly/python` | 185.6 ms | 3.20 ms | 183.1 ms | 195.2 ms | 19.9 MiB | 2.72 G | 8.23× |
| `rbtree_poly/haskell` | 24.3 ms | 4.75 ms | 18.7 ms | 35.9 ms | 16.0 MiB | 201.5 M | 1.08× |
| `rbtree_poly/ocaml` | 13.5 ms | 0.69 ms | 12.4 ms | 16.2 ms | 6.7 MiB | 166.5 M | 0.60× |
| `rbtree_poly/koka` | 7.63 ms | 0.36 ms | 7.20 ms | 9.17 ms | 4.9 MiB | 84.1 M | 0.34× |
| `rbtree_poly/erlang` | 130.0 ms | 5.80 ms | 120.9 ms | 143.1 ms | 68.8 MiB | 1.59 G | 5.77× |
| `rbtree_poly/elixir` | 365.4 ms | 16.3 ms | 341.0 ms | 383.7 ms | 76.0 MiB | 2.59 G | 16.21× |
| `rbtree_poly/go` | 33.8 ms | 1.15 ms | 32.5 ms | 40.1 ms | 11.5 MiB | 702.7 M | 1.50× |

VM / native: 40.11×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rbtree_poly.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rbtree_poly/flux` | 904.1 ms | 1.664 s | 0.543× | 0.081 | within noise | 0.3117× |
| `rbtree_poly/flux-native` | 22.5 ms | 13.8 ms | 1.631× | 0.000 | slower | 0.8775× |
| `rbtree_poly/rust` | 40.6 ms | 19.0 ms | 2.141× | 0.000 | slower | 1.3262× |
| `rbtree_poly/python` | 185.6 ms | 188.3 ms | 0.986× | 0.001 | faster | 0.5895× |
| `rbtree_poly/haskell` | 24.3 ms | 15.7 ms | 1.550× | 0.000 | slower | 0.9933× |
| `rbtree_poly/ocaml` | 13.5 ms | 7.08 ms | 1.906× | 0.000 | slower | 1.0187× |
| `rbtree_poly/koka` | 7.63 ms | 6.36 ms | 1.199× | 0.000 | slower | 0.8567× |
| `rbtree_poly/erlang` | 130.0 ms | 80.0 ms | 1.626× | 0.000 | slower | 0.9723× |
| `rbtree_poly/elixir` | 365.4 ms | 135.4 ms | 2.698× | 0.000 | slower | 1.0311× |
| `rbtree_poly/go` | 33.8 ms | 22.4 ms | 1.509× | 0.000 | slower | 1.0388× |

Geomean of now / baseline: 1.459×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 62 | 82 | -24.39% |
| `aether_dups` | 61 | 63 | -3.17% |
| `aether_reuses` | 13 | 13 | +0.00% |
| `bytecode_bytes` | 13943 | 7629 | +82.76% |
| `compiler_allocs` | 2254080 | 2069726 | +8.91% |
| `core_size` | 610 | 627 | -2.71% |
| `core_unsolved_types` | 46 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 2734547 | 66324042 | -95.88% |
| `vm_instructions` | 67978936 | 100699059 | -32.49% |
<!-- rbtree-poly-report:end -->

## List Lookup

Koka's `lookup-borrow` and `lookup-owned`: a list of 1,000,000 numbers, searched to its end
n times with a closure for the test. Koka's two programs differ only in an annotation that
makes `lookup` borrow the list or own it. Flux has no such annotation, as the compiler
decides it, so there is one program. Koka's port is the borrowing one.

Unlike Koka's, the closure reads the round it is in. Otherwise a compiler could search once
and keep the answer.

The list is built through a function argument, which keeps its element type generic. When this
was written, a loop over a `List<Int>` took time on the VM that grew with the square of its
length ([KI-268](../docs/known_issues.md#ki-268)). A function that calls itself in tail
position no longer does.

Sources:

- `benchmarks/flux/lookup.flx`
- `benchmarks/rust/lookup.rs`
- `benchmarks/go/lookup/main.go`
- `benchmarks/haskell/lookup.hs`
- `benchmarks/ocaml/lookup.ml`
- `benchmarks/koka/lookup.kk`
- `benchmarks/python/lookup.py`
- `benchmarks/erlang/lookup.erl`
- `benchmarks/elixir/lookup.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench lookup
```

Latest report:

<!-- lookup-report:start -->
# List Lookup Benchmark Report

- Generated: 2027-01-02 13:28 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 3 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `lookup/flux` | 800.2 ms | 0.95 ms | 799.1 ms | 800.8 ms | 54.7 MiB | 15.29 G | 45.45× |
| `lookup/flux-native` | 17.6 ms | 1.40 ms | 16.0 ms | 21.1 ms | 32.3 MiB | 148.5 M | 1.00× |
| `lookup/rust` | 15.5 ms | 1.23 ms | 14.1 ms | 22.7 ms | 16.9 MiB | 201.9 M | 0.88× |
| `lookup/python` | 284.6 ms | 17.8 ms | 270.2 ms | 330.6 ms | 121.1 MiB | 3.95 G | 16.16× |
| `lookup/haskell` | 51.8 ms | 3.29 ms | 45.7 ms | 64.4 ms | 55.0 MiB | 600.8 M | 2.94× |
| `lookup/ocaml` | 33.6 ms | 4.15 ms | 31.3 ms | 60.8 ms | 26.4 MiB | 487.4 M | 1.91× |
| `lookup/koka` | 15.5 ms | 0.74 ms | 14.6 ms | 18.5 ms | 25.5 MiB | 136.6 M | 0.88× |
| `lookup/erlang` | 152.5 ms | 10.2 ms | 139.7 ms | 176.2 ms | 118.4 MiB | 1.78 G | 8.66× |
| `lookup/elixir` | 399.0 ms | 19.1 ms | 377.3 ms | 434.8 ms | 125.2 MiB | 2.92 G | 22.66× |
| `lookup/go` | 36.3 ms | 5.32 ms | 30.5 ms | 67.3 ms | 21.1 MiB | 679.8 M | 2.06× |

VM / native: 45.45×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/lookup.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `lookup/flux` | 800.2 ms | 1.104 s | 0.725× | 0.081 | within noise | 0.4241× |
| `lookup/flux-native` | 17.6 ms | 9.51 ms | 1.852× | 0.000 | slower | 1.0747× |
| `lookup/rust` | 15.5 ms | 8.07 ms | 1.918× | 0.000 | slower | 1.0854× |
| `lookup/python` | 284.6 ms | 260.6 ms | 1.092× | 0.000 | slower | 0.6322× |
| `lookup/haskell` | 51.8 ms | 28.8 ms | 1.796× | 0.000 | slower | 1.0059× |
| `lookup/ocaml` | 33.6 ms | 18.1 ms | 1.850× | 0.000 | slower | 1.0145× |
| `lookup/koka` | 15.5 ms | 9.25 ms | 1.676× | 0.000 | slower | 1.0269× |
| `lookup/erlang` | 152.5 ms | 91.2 ms | 1.672× | 0.000 | slower | 0.9797× |
| `lookup/elixir` | 399.0 ms | 153.8 ms | 2.594× | 0.000 | slower | 1.0224× |
| `lookup/go` | 36.3 ms | 18.4 ms | 1.971× | 0.000 | slower | 1.0294× |

Geomean of now / baseline: 1.632×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 2 | 2 | +0.00% |
| `aether_drops` | 36 | 44 | -18.18% |
| `aether_dups` | 2 | 3 | -33.33% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12066 | 6231 | +93.64% |
| `compiler_allocs` | 2077421 | 1916568 | +8.39% |
| `core_size` | 326 | 338 | -3.55% |
| `core_unsolved_types` | 6 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 1000979 | 44003002 | -97.73% |
| `vm_instructions` | 83003830 | 89001991 | -6.74% |
<!-- lookup-report:end -->

## Pythagorean Triples

Koka's `pyth-int`: the Pythagorean triples with a perimeter up to n, counted by three nested
folds. Each fold's step is a closure over the values of the folds around it, and the
innermost gives `Some` to go on or `None` to stop. The work grows with the cube of n.

Sources:

- `benchmarks/flux/pyth.flx`
- `benchmarks/rust/pyth.rs`
- `benchmarks/go/pyth/main.go`
- `benchmarks/haskell/pyth.hs`
- `benchmarks/ocaml/pyth.ml`
- `benchmarks/koka/pyth.kk`
- `benchmarks/python/pyth.py`
- `benchmarks/erlang/pyth.erl`
- `benchmarks/elixir/pyth.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench pyth
```

Latest report:

<!-- pyth-report:start -->
# Pythagorean Triples Benchmark Report

- Generated: 2027-01-02 13:28 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 800 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `pyth/flux` | 723.8 ms | 1.25 ms | 722.7 ms | 725.5 ms | 8.8 MiB | 13.06 G | 155.54× |
| `pyth/flux-native` | 4.65 ms | 2.92 ms | 3.48 ms | 22.1 ms | 1.7 MiB | 27.9 M | 1.00× |
| `pyth/rust` | 4.76 ms | 4.27 ms | 3.14 ms | 33.9 ms | 1.6 MiB | 25.3 M | 1.02× |
| `pyth/python` | 132.1 ms | 3.03 ms | 128.5 ms | 139.6 ms | 13.6 MiB | 2.23 G | 28.39× |
| `pyth/haskell` | 21.6 ms | 2.56 ms | 16.6 ms | 27.9 ms | 11.0 MiB | 155.7 M | 4.64× |
| `pyth/ocaml` | 8.30 ms | 0.92 ms | 7.34 ms | 12.3 ms | 4.3 MiB | 103.5 M | 1.78× |
| `pyth/koka` | 11.0 ms | 3.47 ms | 9.31 ms | 33.8 ms | 2.5 MiB | 90.4 M | 2.36× |
| `pyth/erlang` | 135.8 ms | 16.8 ms | 121.0 ms | 198.9 ms | 60.2 MiB | 1.62 G | 29.19× |
| `pyth/elixir` | 360.9 ms | 21.8 ms | 338.0 ms | 406.0 ms | 67.2 MiB | 2.63 G | 77.56× |
| `pyth/go` | 11.1 ms | 14.1 ms | 5.22 ms | 80.0 ms | 4.0 MiB | 58.0 M | 2.39× |

VM / native: 155.54×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/pyth.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `pyth/flux` | 723.8 ms | 701.9 ms | 1.031× | 0.030 | slower | 0.6110× |
| `pyth/flux-native` | 4.65 ms | 1.67 ms | 2.787× | 0.000 | slower | 1.1128× |
| `pyth/rust` | 4.76 ms | 1.53 ms | 3.105× | 0.000 | slower | 1.0671× |
| `pyth/python` | 132.1 ms | 146.7 ms | 0.901× | 0.000 | faster | 0.5275× |
| `pyth/haskell` | 21.6 ms | 15.9 ms | 1.355× | 0.000 | slower | 0.9913× |
| `pyth/ocaml` | 8.30 ms | 3.92 ms | 2.116× | 0.000 | slower | 1.0264× |
| `pyth/koka` | 11.0 ms | 4.42 ms | 2.481× | 0.000 | slower | 1.0455× |
| `pyth/erlang` | 135.8 ms | 77.7 ms | 1.748× | 0.000 | slower | 0.9827× |
| `pyth/elixir` | 360.9 ms | 134.4 ms | 2.686× | 0.000 | slower | 1.0361× |
| `pyth/go` | 11.1 ms | 3.16 ms | 3.519× | 0.000 | slower | 1.0308× |

Geomean of now / baseline: 1.984×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 2 | 2 | +0.00% |
| `aether_drops` | 40 | 47 | -14.89% |
| `aether_dups` | 2 | 4 | -50.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12139 | 6316 | +92.19% |
| `compiler_allocs` | 2089315 | 1928900 | +8.32% |
| `core_size` | 439 | 463 | -5.18% |
| `core_unsolved_types` | 4 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 1244131 | 17439637 | -92.87% |
| `vm_instructions` | 66189969 | 63173326 | +4.78% |
<!-- pyth-report:end -->

## Hamming Numbers

The numbers up to 10^17 whose only prime factors are 2, 3 and 5, built n times by merging
ordered lists, and summed up into a checksum. It allocates short-lived lists that share
their tails. The limit drops by one each round, so that no round can reuse another's list.
Koka's `hamming-int` counts these numbers with a loop of gcds and builds no list.

On the VM, an Int past 2^45 is stored on the heap, so the VM time includes those
allocations. Haskell's list is strict, as Flux's is, and Python's port merges Python lists
in a loop.

Sources:

- `benchmarks/flux/hamming.flx`
- `benchmarks/rust/hamming.rs`
- `benchmarks/go/hamming/main.go`
- `benchmarks/haskell/hamming.hs`
- `benchmarks/ocaml/hamming.ml`
- `benchmarks/koka/hamming.kk`
- `benchmarks/python/hamming.py`
- `benchmarks/erlang/hamming.erl`
- `benchmarks/elixir/hamming.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench hamming
```

Latest report:

<!-- hamming-report:start -->
# Hamming Numbers Benchmark Report

- Generated: 2027-01-02 13:29 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 20 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `hamming/flux` | 694.1 ms | 6.97 ms | 689.4 ms | 704.4 ms | 12.2 MiB | 12.90 G | 32.22× |
| `hamming/flux-native` | 21.5 ms | 0.40 ms | 20.8 ms | 22.3 ms | 2.5 MiB | 121.7 M | 1.00× |
| `hamming/rust` | 62.9 ms | 0.51 ms | 62.0 ms | 64.2 ms | 3.1 MiB | 729.0 M | 2.92× |
| `hamming/python` | 142.4 ms | 10.5 ms | 134.4 ms | 172.6 ms | 14.7 MiB | 2.46 G | 6.61× |
| `hamming/haskell` | 20.9 ms | 1.83 ms | 16.1 ms | 23.5 ms | 12.9 MiB | 141.8 M | 0.97× |
| `hamming/ocaml` | 20.3 ms | 6.53 ms | 18.2 ms | 52.1 ms | 5.7 MiB | 101.3 M | 0.94× |
| `hamming/koka` | 12.6 ms | 3.68 ms | 11.2 ms | 36.0 ms | 2.8 MiB | 120.8 M | 0.58× |
| `hamming/erlang` | 141.3 ms | 11.5 ms | 130.9 ms | 174.5 ms | 63.2 MiB | 1.57 G | 6.56× |
| `hamming/elixir` | 364.0 ms | 18.4 ms | 339.0 ms | 385.5 ms | 71.1 MiB | 2.58 G | 16.90× |
| `hamming/go` | 34.8 ms | 3.45 ms | 31.9 ms | 51.1 ms | 12.1 MiB | 436.2 M | 1.61× |

VM / native: 32.22×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/hamming.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `hamming/flux` | 694.1 ms | 951.4 ms | 0.730× | 0.052 | within noise | 0.4447× |
| `hamming/flux-native` | 21.5 ms | 16.8 ms | 1.282× | 0.000 | slower | 0.7114× |
| `hamming/rust` | 62.9 ms | 36.7 ms | 1.718× | 0.000 | slower | 1.1885× |
| `hamming/python` | 142.4 ms | 174.7 ms | 0.815× | 0.000 | faster | 0.5074× |
| `hamming/haskell` | 20.9 ms | 15.9 ms | 1.318× | 0.000 | slower | 0.9884× |
| `hamming/ocaml` | 20.3 ms | 12.3 ms | 1.646× | 0.000 | slower | 1.0283× |
| `hamming/koka` | 12.6 ms | 6.62 ms | 1.899× | 0.000 | slower | 0.9692× |
| `hamming/erlang` | 141.3 ms | 86.9 ms | 1.625× | 0.000 | slower | 0.9660× |
| `hamming/elixir` | 364.0 ms | 146.8 ms | 2.479× | 0.000 | slower | 1.0198× |
| `hamming/go` | 34.8 ms | 22.7 ms | 1.531× | 0.000 | slower | 0.9938× |

Geomean of now / baseline: 1.420×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 2 | 2 | +0.00% |
| `aether_drops` | 54 | 45 | +20.00% |
| `aether_dups` | 20 | 8 | +150.00% |
| `aether_reuses` | 3 | 3 | +0.00% |
| `bytecode_bytes` | 12489 | 6385 | +95.60% |
| `compiler_allocs` | 2157161 | 1926952 | +11.95% |
| `core_size` | 401 | 388 | +3.35% |
| `core_unsolved_types` | 8 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 3936746 | 48100752 | -91.82% |
| `vm_instructions` | 56905563 | 57276395 | -0.65% |
<!-- hamming-report:end -->

## Peano Powers

nofib's `exp3_8`: 3^8 in Peano naturals, n times, as a sum. nofib's `x * S y = x * y + x`
recurses on the large operand, which Haskell's laziness makes cheap; in a strict language
it nests as deep as the result. Here multiplication and powers loop with an accumulator,
so each addition copies only the small operand onto a shared tail. It allocates millions
of one-field cells that die young. Odd rounds start the product at 2, so no round's
result is another's.

Sources:

- `benchmarks/flux/exp3_8.flx`
- `benchmarks/rust/exp3_8.rs`
- `benchmarks/go/exp3_8/main.go`
- `benchmarks/haskell/exp3-8.hs`
- `benchmarks/ocaml/exp3_8.ml`
- `benchmarks/koka/exp3-8.kk`
- `benchmarks/python/exp3_8.py`
- `benchmarks/erlang/exp3_8.erl`
- `benchmarks/elixir/exp3_8.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench exp3_8
```

Latest report:

<!-- exp3-8-report:start -->
# Peano Powers Benchmark Report

- Generated: 2027-01-02 13:30 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `exp3_8/flux` | 890.8 ms | 15.6 ms | 881.4 ms | 908.9 ms | 9.7 MiB | 16.14 G | 30.19× |
| `exp3_8/flux-native` | 29.5 ms | 8.16 ms | 26.6 ms | 72.4 ms | 2.0 MiB | 336.8 M | 1.00× |
| `exp3_8/rust` | 88.6 ms | 4.51 ms | 86.7 ms | 111.8 ms | 2.6 MiB | 1.24 G | 3.00× |
| `exp3_8/python` | 276.5 ms | 12.8 ms | 265.3 ms | 306.0 ms | 16.4 MiB | 4.32 G | 9.37× |
| `exp3_8/haskell` | 22.5 ms | 3.70 ms | 18.7 ms | 35.6 ms | 11.0 MiB | 234.6 M | 0.76× |
| `exp3_8/ocaml` | 12.8 ms | 5.33 ms | 11.6 ms | 49.7 ms | 5.1 MiB | 152.5 M | 0.43× |
| `exp3_8/koka` | 19.2 ms | 3.16 ms | 18.3 ms | 41.0 ms | 2.8 MiB | 244.3 M | 0.65× |
| `exp3_8/erlang` | 162.5 ms | 12.0 ms | 152.9 ms | 200.3 ms | 64.0 MiB | 1.98 G | 5.51× |
| `exp3_8/elixir` | 402.1 ms | 34.3 ms | 378.0 ms | 475.4 ms | 71.1 MiB | 2.97 G | 13.63× |
| `exp3_8/go` | 26.0 ms | 6.75 ms | 22.8 ms | 53.2 ms | 9.9 MiB | 399.0 M | 0.88× |

VM / native: 30.19×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/exp3_8.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `exp3_8/flux` | 890.8 ms | 1.282 s | 0.695× | 0.081 | within noise | 0.3798× |
| `exp3_8/flux-native` | 29.5 ms | 14.7 ms | 2.009× | 0.000 | slower | 1.0054× |
| `exp3_8/rust` | 88.6 ms | 49.9 ms | 1.777× | 0.000 | slower | 1.1202× |
| `exp3_8/python` | 276.5 ms | 298.5 ms | 0.926× | 0.003 | faster | 0.5849× |
| `exp3_8/haskell` | 22.5 ms | 16.0 ms | 1.407× | 0.000 | slower | 0.9941× |
| `exp3_8/ocaml` | 12.8 ms | 6.57 ms | 1.953× | 0.000 | slower | 1.0204× |
| `exp3_8/koka` | 19.2 ms | 12.6 ms | 1.517× | 0.000 | slower | 0.9981× |
| `exp3_8/erlang` | 162.5 ms | 96.1 ms | 1.692× | 0.000 | slower | 0.9484× |
| `exp3_8/elixir` | 402.1 ms | 155.1 ms | 2.592× | 0.000 | slower | 0.9941× |
| `exp3_8/go` | 26.0 ms | 18.7 ms | 1.388× | 0.000 | slower | 0.9492× |

Geomean of now / baseline: 1.502×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 37 | 43 | -13.95% |
| `aether_dups` | 3 | 4 | -25.00% |
| `aether_reuses` | 1 | 1 | +0.00% |
| `bytecode_bytes` | 12194 | 6353 | +91.94% |
| `compiler_allocs` | 2075755 | 1920116 | +8.11% |
| `core_size` | 351 | 363 | -3.31% |
| `core_unsolved_types` | 8 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 2955477 | 69909586 | -95.77% |
| `vm_instructions` | 72878237 | 75830495 | -3.89% |
<!-- exp3-8-report:end -->

## Clausal Form

nofib's `clausify`: the formula `(a = a = a) = (a = a = a) = (a = a = a)` put in clausal
form by eliminating `=` and `=>`, pushing negations in and disjunctions below
conjunctions, then collecting the clauses that aren't tautologies. Eliminating each `=`
doubles the formula. nofib parses the formula from its input; here it is built, with a
different symbol each round. The passes are nested constructor patterns, and the
compiler reports one arm of `disin` as redundant, which it is not (KI-280).

Sources:

- `benchmarks/flux/clausify.flx`
- `benchmarks/rust/clausify.rs`
- `benchmarks/go/clausify/main.go`
- `benchmarks/haskell/clausify.hs`
- `benchmarks/ocaml/clausify.ml`
- `benchmarks/koka/clausify.kk`
- `benchmarks/python/clausify.py`
- `benchmarks/erlang/clausify.erl`
- `benchmarks/elixir/clausify.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench clausify
```

Latest report:

<!-- clausify-report:start -->
# Clausal Form Benchmark Report

- Generated: 2027-01-02 13:30 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 10 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `clausify/flux` | 775.3 ms | 0.95 ms | 774.4 ms | 776.3 ms | 14.5 MiB | 12.85 G | 39.46× |
| `clausify/flux-native` | 19.6 ms | 6.90 ms | 17.6 ms | 59.8 ms | 3.5 MiB | 215.4 M | 1.00× |
| `clausify/rust` | 44.5 ms | 0.94 ms | 43.3 ms | 48.8 ms | 5.2 MiB | 686.2 M | 2.27× |
| `clausify/python` | 282.0 ms | 17.2 ms | 269.2 ms | 319.9 ms | 21.8 MiB | 3.99 G | 14.35× |
| `clausify/haskell` | 24.3 ms | 6.35 ms | 18.7 ms | 54.0 ms | 12.0 MiB | 147.6 M | 1.24× |
| `clausify/ocaml` | 24.4 ms | 0.65 ms | 23.7 ms | 28.1 ms | 7.9 MiB | 320.8 M | 1.24× |
| `clausify/koka` | 14.9 ms | 4.57 ms | 13.6 ms | 46.2 ms | 4.4 MiB | 174.7 M | 0.76× |
| `clausify/erlang` | 152.3 ms | 18.4 ms | 134.3 ms | 192.0 ms | 87.3 MiB | 1.74 G | 7.75× |
| `clausify/elixir` | 363.0 ms | 18.6 ms | 341.5 ms | 396.6 ms | 94.2 MiB | 2.71 G | 18.48× |
| `clausify/go` | 26.2 ms | 3.44 ms | 24.2 ms | 42.7 ms | 11.2 MiB | 425.1 M | 1.33× |

VM / native: 39.46×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/clausify.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `clausify/flux` | 775.3 ms | 1.106 s | 0.701× | 0.081 | within noise | 0.3934× |
| `clausify/flux-native` | 19.6 ms | 10.8 ms | 1.820× | 0.000 | slower | 1.0183× |
| `clausify/rust` | 44.5 ms | 23.6 ms | 1.888× | 0.000 | slower | 1.1636× |
| `clausify/python` | 282.0 ms | 293.8 ms | 0.960× | 0.019 | faster | 0.5325× |
| `clausify/haskell` | 24.3 ms | 15.9 ms | 1.527× | 0.000 | slower | 0.9907× |
| `clausify/ocaml` | 24.4 ms | 14.3 ms | 1.711× | 0.000 | slower | 1.0110× |
| `clausify/koka` | 14.9 ms | 8.97 ms | 1.657× | 0.000 | slower | 0.9736× |
| `clausify/erlang` | 152.3 ms | 91.4 ms | 1.666× | 0.000 | slower | 0.9449× |
| `clausify/elixir` | 363.0 ms | 149.7 ms | 2.426× | 0.000 | slower | 0.9900× |
| `clausify/go` | 26.2 ms | 17.2 ms | 1.519× | 0.000 | slower | 0.9567× |

Geomean of now / baseline: 1.509×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 5 | 5 | +0.00% |
| `aether_drops` | 60 | 66 | -9.09% |
| `aether_dups` | 52 | 53 | -1.89% |
| `aether_reuses` | 10 | 10 | +0.00% |
| `bytecode_bytes` | 13814 | 7980 | +73.11% |
| `compiler_allocs` | 2197822 | 2044152 | +7.52% |
| `core_size` | 910 | 922 | -1.30% |
| `core_unsolved_types` | 74 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 1507535 | 50421236 | -97.01% |
| `vm_instructions` | 62011239 | 62533747 | -0.84% |
<!-- clausify-report:end -->

## Lambda Interpreter

After nofib's `lambda`: an interpreter for a small lambda calculus, with de Bruijn
variables, environment lists and closures. Each round multiplies two Church numerals and
applies the product to a successor function and 0, about 20,000 applications.

Sources:

- `benchmarks/flux/lambda.flx`
- `benchmarks/rust/lambda.rs`
- `benchmarks/go/lambda/main.go`
- `benchmarks/haskell/lambda.hs`
- `benchmarks/ocaml/lambda.ml`
- `benchmarks/koka/lambda.kk`
- `benchmarks/python/lambda.py`
- `benchmarks/erlang/lambda.erl`
- `benchmarks/elixir/lambda.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench lambda
```

Latest report:

<!-- lambda-report:start -->
# Lambda Interpreter Benchmark Report

- Generated: 2027-01-02 13:31 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 40 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `lambda/flux` | 835.8 ms | 18.2 ms | 824.3 ms | 856.7 ms | 9.0 MiB | 14.23 G | 30.74× |
| `lambda/flux-native` | 27.2 ms | 5.63 ms | 24.8 ms | 61.1 ms | 1.7 MiB | 318.4 M | 1.00× |
| `lambda/rust` | 19.1 ms | 5.70 ms | 17.4 ms | 57.8 ms | 1.7 MiB | 249.2 M | 0.70× |
| `lambda/python` | 185.3 ms | 10.6 ms | 179.1 ms | 222.6 ms | 13.7 MiB | 3.23 G | 6.82× |
| `lambda/haskell` | 21.4 ms | 3.36 ms | 17.2 ms | 41.1 ms | 10.9 MiB | 154.3 M | 0.79× |
| `lambda/ocaml` | 12.0 ms | 0.26 ms | 11.5 ms | 12.6 ms | 4.4 MiB | 108.0 M | 0.44× |
| `lambda/koka` | 17.2 ms | 0.39 ms | 16.5 ms | 18.4 ms | 2.5 MiB | 234.9 M | 0.63× |
| `lambda/erlang` | 130.7 ms | 6.70 ms | 118.5 ms | 149.6 ms | 60.1 MiB | 1.59 G | 4.81× |
| `lambda/elixir` | 361.2 ms | 15.0 ms | 344.0 ms | 390.6 ms | 67.3 MiB | 2.63 G | 13.29× |
| `lambda/go` | 20.8 ms | 2.36 ms | 19.1 ms | 35.6 ms | 10.2 MiB | 280.0 M | 0.76× |

VM / native: 30.74×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/lambda.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `lambda/flux` | 835.8 ms | 1.153 s | 0.725× | 0.081 | within noise | 0.4069× |
| `lambda/flux-native` | 27.2 ms | 11.3 ms | 2.404× | 0.000 | slower | 1.0152× |
| `lambda/rust` | 19.1 ms | 8.26 ms | 2.307× | 0.000 | slower | 1.2140× |
| `lambda/python` | 185.3 ms | 236.6 ms | 0.783× | 0.000 | faster | 0.4989× |
| `lambda/haskell` | 21.4 ms | 15.9 ms | 1.347× | 0.000 | slower | 0.9916× |
| `lambda/ocaml` | 12.0 ms | 5.40 ms | 2.220× | 0.000 | slower | 1.0257× |
| `lambda/koka` | 17.2 ms | 9.08 ms | 1.890× | 0.000 | slower | 0.9917× |
| `lambda/erlang` | 130.7 ms | 80.7 ms | 1.620× | 0.000 | slower | 0.9621× |
| `lambda/elixir` | 361.2 ms | 140.0 ms | 2.580× | 0.000 | slower | 1.0225× |
| `lambda/go` | 20.8 ms | 13.0 ms | 1.595× | 0.000 | slower | 1.0055× |

Geomean of now / baseline: 1.612×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 2 | 2 | +0.00% |
| `aether_drops` | 51 | 57 | -10.53% |
| `aether_dups` | 17 | 18 | -5.56% |
| `aether_reuses` | 3 | 3 | +0.00% |
| `bytecode_bytes` | 12594 | 6753 | +86.49% |
| `compiler_allocs` | 2109859 | 1955557 | +7.89% |
| `core_size` | 509 | 521 | -2.30% |
| `core_unsolved_types` | 51 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 847068 | 51935843 | -98.37% |
| `vm_instructions` | 72707463 | 74786701 | -2.78% |
<!-- lambda-report:end -->

## Game of Life

After nofib's `life`: Conway's Game of Life on a 48 × 48 board kept as a list of rows of
0s and 1s, with dead cells past the edges. Each generation rebuilds every row from the
sums of three rows. It starts from an R-pentomino and prints the population at the end.

Sources:

- `benchmarks/flux/life.flx`
- `benchmarks/rust/life.rs`
- `benchmarks/go/life/main.go`
- `benchmarks/haskell/life.hs`
- `benchmarks/ocaml/life.ml`
- `benchmarks/koka/life.kk`
- `benchmarks/python/life.py`
- `benchmarks/erlang/life.erl`
- `benchmarks/elixir/life.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench life
```

Latest report:

<!-- life-report:start -->
# Game of Life Benchmark Report

- Generated: 2027-01-02 13:31 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `life/flux` | 994.3 ms | 4.66 ms | 989.0 ms | 997.4 ms | 9.1 MiB | 18.57 G | 29.71× |
| `life/flux-native` | 33.5 ms | 0.72 ms | 32.9 ms | 38.2 ms | 1.7 MiB | 373.6 M | 1.00× |
| `life/rust` | 74.8 ms | 2.27 ms | 72.3 ms | 86.8 ms | 1.9 MiB | 925.5 M | 2.23× |
| `life/python` | 154.5 ms | 4.38 ms | 149.2 ms | 161.8 ms | 14.1 MiB | 2.45 G | 4.62× |
| `life/haskell` | 21.2 ms | 3.78 ms | 15.7 ms | 38.2 ms | 10.9 MiB | 186.1 M | 0.63× |
| `life/ocaml` | 18.5 ms | 2.44 ms | 17.6 ms | 35.1 ms | 5.1 MiB | 133.4 M | 0.55× |
| `life/koka` | 11.5 ms | 2.99 ms | 10.3 ms | 31.3 ms | 2.5 MiB | 140.4 M | 0.34× |
| `life/erlang` | 138.0 ms | 8.92 ms | 128.5 ms | 169.6 ms | 60.5 MiB | 1.58 G | 4.12× |
| `life/elixir` | 356.6 ms | 8.45 ms | 347.8 ms | 372.4 ms | 67.5 MiB | 2.59 G | 10.65× |
| `life/go` | 38.7 ms | 2.33 ms | 36.5 ms | 49.3 ms | 10.4 MiB | 446.9 M | 1.16× |

VM / native: 29.71×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/life.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `life/flux` | 994.3 ms | 1.253 s | 0.794× | 0.081 | within noise | 0.4794× |
| `life/flux-native` | 33.5 ms | 12.7 ms | 2.644× | 0.000 | slower | 1.0210× |
| `life/rust` | 74.8 ms | 31.9 ms | 2.342× | 0.000 | slower | 1.2493× |
| `life/python` | 154.5 ms | 197.7 ms | 0.782× | 0.000 | faster | 0.5228× |
| `life/haskell` | 21.2 ms | 15.8 ms | 1.346× | 0.000 | slower | 0.9898× |
| `life/ocaml` | 18.5 ms | 10.8 ms | 1.716× | 0.000 | slower | 1.0223× |
| `life/koka` | 11.5 ms | 7.11 ms | 1.615× | 0.000 | slower | 0.9482× |
| `life/erlang` | 138.0 ms | 83.2 ms | 1.659× | 0.000 | slower | 0.9489× |
| `life/elixir` | 356.6 ms | 142.7 ms | 2.500× | 0.000 | slower | 1.0082× |
| `life/go` | 38.7 ms | 18.7 ms | 2.076× | 0.000 | slower | 1.0081× |

Geomean of now / baseline: 1.618×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 7 | 7 | +0.00% |
| `aether_drops` | 73 | 79 | -7.59% |
| `aether_dups` | 23 | 24 | -4.17% |
| `aether_reuses` | 7 | 7 | +0.00% |
| `bytecode_bytes` | 12954 | 7115 | +82.07% |
| `compiler_allocs` | 2156458 | 1995369 | +8.07% |
| `core_size` | 654 | 663 | -1.36% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 2297795 | 54464503 | -95.78% |
| `vm_instructions` | 93073524 | 93074236 | -0.00% |
<!-- life-report:end -->

## Knight's Tour

After nofib's `knights`: a knight's tour of an 8 × 8 board by Warnsdorff's rule, which
moves to the free square with the fewest onward moves. The visited squares are a list,
searched at every test, as nofib's are. Each round starts from another square, and a
tour that gets stuck ends there.

Sources:

- `benchmarks/flux/knights.flx`
- `benchmarks/rust/knights.rs`
- `benchmarks/go/knights/main.go`
- `benchmarks/haskell/knights.hs`
- `benchmarks/ocaml/knights.ml`
- `benchmarks/koka/knights.kk`
- `benchmarks/python/knights.py`
- `benchmarks/erlang/knights.erl`
- `benchmarks/elixir/knights.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench knights
```

Latest report:

<!-- knights-report:start -->
# Knight's Tour Benchmark Report

- Generated: 2027-01-02 13:32 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 128 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `knights/flux` | 740.6 ms | 1.29 ms | 739.3 ms | 742.1 ms | 9.1 MiB | 14.21 G | 87.79× |
| `knights/flux-native` | 8.44 ms | 0.44 ms | 7.87 ms | 10.3 ms | 1.7 MiB | 63.3 M | 1.00× |
| `knights/rust` | 7.70 ms | 0.35 ms | 7.22 ms | 9.23 ms | 1.6 MiB | 37.7 M | 0.91× |
| `knights/python` | 100.1 ms | 9.08 ms | 94.1 ms | 129.3 ms | 13.8 MiB | 1.34 G | 11.86× |
| `knights/haskell` | 21.0 ms | 1.72 ms | 16.4 ms | 23.3 ms | 10.9 MiB | 96.3 M | 2.49× |
| `knights/ocaml` | 9.58 ms | 1.86 ms | 8.56 ms | 22.2 ms | 2.4 MiB | 67.3 M | 1.14× |
| `knights/koka` | 12.4 ms | 0.51 ms | 11.6 ms | 14.5 ms | 2.5 MiB | 131.1 M | 1.47× |
| `knights/erlang` | 125.8 ms | 4.87 ms | 116.2 ms | 135.4 ms | 60.1 MiB | 1.54 G | 14.91× |
| `knights/elixir` | 365.6 ms | 15.2 ms | 342.5 ms | 382.6 ms | 67.2 MiB | 2.59 G | 43.34× |
| `knights/go` | 10.1 ms | 3.31 ms | 8.43 ms | 28.2 ms | 4.1 MiB | 41.9 M | 1.19× |

VM / native: 87.79×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/knights.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `knights/flux` | 740.6 ms | 1.064 s | 0.696× | 0.052 | within noise | 0.4173× |
| `knights/flux-native` | 8.44 ms | 4.80 ms | 1.759× | 0.000 | slower | 1.1143× |
| `knights/rust` | 7.70 ms | 4.56 ms | 1.689× | 0.000 | slower | 1.0645× |
| `knights/python` | 100.1 ms | 94.4 ms | 1.060× | 0.000 | slower | 0.5260× |
| `knights/haskell` | 21.0 ms | 15.4 ms | 1.361× | 0.000 | slower | 0.9838× |
| `knights/ocaml` | 9.58 ms | 5.45 ms | 1.757× | 0.000 | slower | 1.0441× |
| `knights/koka` | 12.4 ms | 6.41 ms | 1.934× | 0.000 | slower | 1.0254× |
| `knights/erlang` | 125.8 ms | 80.7 ms | 1.558× | 0.000 | slower | 0.9609× |
| `knights/elixir` | 365.6 ms | 148.0 ms | 2.470× | 0.000 | slower | 1.0275× |
| `knights/go` | 10.1 ms | 6.37 ms | 1.582× | 0.000 | slower | 1.0402× |

Geomean of now / baseline: 1.510×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 1 | 1 | +0.00% |
| `aether_drops` | 36 | 42 | -14.29% |
| `aether_dups` | 2 | 3 | -33.33% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12837 | 6820 | +88.23% |
| `compiler_allocs` | 2129417 | 1961743 | +8.55% |
| `core_size` | 661 | 676 | -2.22% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 9222 | 44032351 | -99.98% |
| `vm_instructions` | 81212687 | 84924590 | -4.37% |
<!-- knights-report:end -->

## Boyer Rewriting

nofib's `boyer`, the Gabriel benchmark: a theorem rewritten with a set of lemmas until it
is a tautology of nested ifs. The lemmas and the theorem are nofib's, in its order.
nofib keeps each symbol's lemmas inside every term that applies it, a cycle only
laziness can build; here, as in the Scheme original, they are in a table built once and
indexed by the symbol. Every round proves the same theorem, so the Haskell port stops
GHC from sharing the work between rounds.

Sources:

- `benchmarks/flux/boyer.flx`
- `benchmarks/rust/boyer.rs`
- `benchmarks/go/boyer/main.go`
- `benchmarks/haskell/boyer.hs`
- `benchmarks/ocaml/boyer.ml`
- `benchmarks/koka/boyer.kk`
- `benchmarks/python/boyer.py`
- `benchmarks/erlang/boyer.erl`
- `benchmarks/elixir/boyer.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench boyer
```

Latest report:

<!-- boyer-report:start -->
# Boyer Rewriting Benchmark Report

- Generated: 2027-01-02 13:32 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 4 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `boyer/flux` | 824.0 ms | 0.41 ms | 823.6 ms | 824.4 ms | 14.2 MiB | 13.75 G | 42.05× |
| `boyer/flux-native` | 19.6 ms | 1.68 ms | 18.3 ms | 30.0 ms | 3.2 MiB | 270.0 M | 1.00× |
| `boyer/rust` | 20.1 ms | 1.23 ms | 19.2 ms | 25.8 ms | 3.4 MiB | 280.5 M | 1.02× |
| `boyer/python` | 191.7 ms | 5.55 ms | 186.1 ms | 202.1 ms | 21.0 MiB | 2.58 G | 9.78× |
| `boyer/haskell` | 20.7 ms | 1.23 ms | 16.8 ms | 25.7 ms | 12.0 MiB | 164.3 M | 1.06× |
| `boyer/ocaml` | 14.0 ms | 0.37 ms | 13.4 ms | 15.0 ms | 6.5 MiB | 178.4 M | 0.71× |
| `boyer/koka` | 15.3 ms | 1.98 ms | 14.5 ms | 26.9 ms | 3.7 MiB | 209.5 M | 0.78× |
| `boyer/erlang` | 131.0 ms | 4.67 ms | 121.9 ms | 138.8 ms | 69.3 MiB | 1.62 G | 6.69× |
| `boyer/elixir` | 364.0 ms | 9.97 ms | 352.2 ms | 378.7 ms | 76.3 MiB | 2.61 G | 18.58× |
| `boyer/go` | 18.8 ms | 4.31 ms | 16.9 ms | 47.0 ms | 10.5 MiB | 305.9 M | 0.96× |

VM / native: 42.05×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/boyer.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `boyer/flux` | 824.0 ms | 1.202 s | 0.686× | 0.081 | within noise | 0.3999× |
| `boyer/flux-native` | 19.6 ms | 10.8 ms | 1.818× | 0.000 | slower | 0.9677× |
| `boyer/rust` | 20.1 ms | 9.61 ms | 2.088× | 0.000 | slower | 1.1534× |
| `boyer/python` | 191.7 ms | 207.4 ms | 0.924× | 0.000 | faster | 0.5346× |
| `boyer/haskell` | 20.7 ms | 15.8 ms | 1.313× | 0.000 | slower | 0.9871× |
| `boyer/ocaml` | 14.0 ms | 7.61 ms | 1.835× | 0.000 | slower | 1.0194× |
| `boyer/koka` | 15.3 ms | 8.64 ms | 1.766× | 0.000 | slower | 1.0091× |
| `boyer/erlang` | 131.0 ms | 85.3 ms | 1.537× | 0.000 | slower | 0.9483× |
| `boyer/elixir` | 364.0 ms | 147.8 ms | 2.462× | 0.000 | slower | 0.9976× |
| `boyer/go` | 18.8 ms | 11.5 ms | 1.639× | 0.000 | slower | 1.0061× |

Geomean of now / baseline: 1.514×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 6 | 6 | +0.00% |
| `aether_drops` | 84 | 88 | -4.55% |
| `aether_dups` | 27 | 28 | -3.57% |
| `aether_reuses` | 3 | 3 | +0.00% |
| `bytecode_bytes` | 17700 | 11660 | +51.80% |
| `compiler_allocs` | 2785802 | 2631588 | +5.86% |
| `core_size` | 3001 | 3016 | -0.50% |
| `core_unsolved_types` | 266 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 1471778 | 54184312 | -97.28% |
| `vm_instructions` | 69090899 | 69459581 | -0.53% |
<!-- boyer-report:end -->

## Constraint Solvers

nofib's `constraints` (Tolmach and Nordin, WAAAPL '99): five solvers count the n-queens
solutions, by backtracking, backmarking, conflict-directed backjumping in two forms, and
forward checking. nofib writes each as a lazy pass over the whole search tree; a strict
language can't build that tree, so each solver here is the search its passes force.
Backmarking and forward checking build a node's table of conflicts whole when the node
is expanded, where nofib's is built only as far as it is read, and the backjumping
solvers compute a node's label and its solutions in one pass. Round i solves 6 + i % 3
queens with all five.

Sources:

- `benchmarks/flux/constraints.flx`
- `benchmarks/rust/constraints.rs`
- `benchmarks/go/constraints/main.go`
- `benchmarks/haskell/constraints.hs`
- `benchmarks/ocaml/constraints.ml`
- `benchmarks/koka/constraints.kk`
- `benchmarks/python/constraints.py`
- `benchmarks/erlang/constraints.erl`
- `benchmarks/elixir/constraints.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench constraints
```

Latest report:

<!-- constraints-report:start -->
# Constraint Solvers Benchmark Report

- Generated: 2027-01-02 13:33 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `constraints/flux` | 650.5 ms | 2.58 ms | 647.2 ms | 653.4 ms | 9.6 MiB | 11.48 G | 37.57× |
| `constraints/flux-native` | 17.3 ms | 0.80 ms | 16.6 ms | 22.2 ms | 1.7 MiB | 217.2 M | 1.00× |
| `constraints/rust` | 25.2 ms | 0.26 ms | 24.8 ms | 25.8 ms | 1.7 MiB | 388.9 M | 1.46× |
| `constraints/python` | 136.1 ms | 5.10 ms | 130.8 ms | 150.2 ms | 14.8 MiB | 1.88 G | 7.86× |
| `constraints/haskell` | 21.0 ms | 6.50 ms | 16.0 ms | 57.1 ms | 10.9 MiB | 116.9 M | 1.21× |
| `constraints/ocaml` | 13.2 ms | 11.1 ms | 8.66 ms | 54.2 ms | 4.4 MiB | 76.1 M | 0.76× |
| `constraints/koka` | 15.0 ms | 4.91 ms | 13.6 ms | 48.8 ms | 2.5 MiB | 161.8 M | 0.87× |
| `constraints/erlang` | 130.1 ms | 9.54 ms | 120.2 ms | 160.0 ms | 60.2 MiB | 1.55 G | 7.51× |
| `constraints/elixir` | 356.1 ms | 10.4 ms | 334.5 ms | 368.5 ms | 67.6 MiB | 2.57 G | 20.56× |
| `constraints/go` | 15.2 ms | 0.34 ms | 14.4 ms | 16.0 ms | 9.8 MiB | 205.6 M | 0.88× |

VM / native: 37.57×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/constraints.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `constraints/flux` | 650.5 ms | 917.1 ms | 0.709× | 0.052 | within noise | 0.4346× |
| `constraints/flux-native` | 17.3 ms | 9.68 ms | 1.788× | 0.000 | slower | 1.0611× |
| `constraints/rust` | 25.2 ms | 11.6 ms | 2.167× | 0.000 | slower | 1.2845× |
| `constraints/python` | 136.1 ms | 138.5 ms | 0.982× | 0.020 | faster | 0.5391× |
| `constraints/haskell` | 21.0 ms | 16.0 ms | 1.308× | 0.000 | slower | 0.9890× |
| `constraints/ocaml` | 13.2 ms | 5.32 ms | 2.478× | 0.000 | slower | 1.0377× |
| `constraints/koka` | 15.0 ms | 8.20 ms | 1.829× | 0.000 | slower | 0.9924× |
| `constraints/erlang` | 130.1 ms | 81.6 ms | 1.594× | 0.000 | slower | 0.9509× |
| `constraints/elixir` | 356.1 ms | 139.7 ms | 2.549× | 0.000 | slower | 1.0093× |
| `constraints/go` | 15.2 ms | 9.59 ms | 1.581× | 0.000 | slower | 1.0088× |

Geomean of now / baseline: 1.589×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 11 | 11 | +0.00% |
| `aether_drops` | 101 | 102 | -0.98% |
| `aether_dups` | 52 | 53 | -1.89% |
| `aether_reuses` | 6 | 6 | +0.00% |
| `bytecode_bytes` | 14332 | 8497 | +68.67% |
| `compiler_allocs` | 2314079 | 2154961 | +7.38% |
| `core_size` | 1581 | 1590 | -0.57% |
| `core_unsolved_types` | 42 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 1045674 | 36192940 | -97.11% |
| `vm_instructions` | 59579992 | 60834660 | -2.06% |
<!-- constraints-report:end -->

## Fannkuch Redux

The Benchmarks Game's fannkuch-redux: for every permutation of 0..n−1, in the order the
reference programs visit them, flip the prefix whose length is the first element until that
element is 0. It prints the checksum and the most flips. The permutation and its counters
are arrays, updated in place when nothing else holds them; the flips work on a copy.

Sources:

- `benchmarks/flux/fannkuch_redux.flx`
- `benchmarks/rust/fannkuch_redux.rs`
- `benchmarks/go/fannkuch_redux/main.go`
- `benchmarks/haskell/fannkuch-redux.hs`
- `benchmarks/ocaml/fannkuch_redux.ml`
- `benchmarks/koka/fannkuch-redux.kk`
- `benchmarks/python/fannkuch_redux.py`
- `benchmarks/erlang/fannkuch_redux.erl`
- `benchmarks/elixir/fannkuch_redux.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench fannkuch_redux
```

Latest report:

<!-- fannkuch-redux-report:start -->
# Fannkuch Redux Benchmark Report

- Generated: 2027-01-02 13:33 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 8 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `fannkuch_redux/flux` | 507.1 ms | 2.94 ms | 503.5 ms | 510.5 ms | 9.1 MiB | 9.02 G | 48.90× |
| `fannkuch_redux/flux-native` | 10.4 ms | 1.84 ms | 9.27 ms | 19.5 ms | 1.7 MiB | 131.7 M | 1.00× |
| `fannkuch_redux/rust` | 4.70 ms | 2.09 ms | 4.08 ms | 19.0 ms | 1.5 MiB | 24.1 M | 0.45× |
| `fannkuch_redux/python` | 55.4 ms | 4.94 ms | 52.5 ms | 80.9 ms | 13.6 MiB | 685.2 M | 5.34× |
| `fannkuch_redux/haskell` | 20.8 ms | 1.50 ms | 16.4 ms | 23.4 ms | 11.0 MiB | 83.7 M | 2.00× |
| `fannkuch_redux/ocaml` | 6.83 ms | 0.44 ms | 5.96 ms | 7.68 ms | 2.2 MiB | 46.2 M | 0.66× |
| `fannkuch_redux/koka` | 27.5 ms | 0.68 ms | 26.0 ms | 29.0 ms | 2.7 MiB | 427.3 M | 2.65× |
| `fannkuch_redux/erlang` | 139.8 ms | 14.4 ms | 127.5 ms | 195.7 ms | 60.1 MiB | 1.74 G | 13.48× |
| `fannkuch_redux/elixir` | 361.1 ms | 10.6 ms | 344.9 ms | 374.1 ms | 68.0 MiB | 2.73 G | 34.81× |
| `fannkuch_redux/go` | 5.07 ms | 0.27 ms | 4.78 ms | 6.38 ms | 4.0 MiB | 30.3 M | 0.49× |

VM / native: 48.90×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/fannkuch_redux.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `fannkuch_redux/flux` | 507.1 ms | 662.4 ms | 0.766× | 0.020 | faster | 0.4770× |
| `fannkuch_redux/flux-native` | 10.4 ms | 7.92 ms | 1.310× | 0.000 | slower | 0.8099× |
| `fannkuch_redux/rust` | 4.70 ms | 2.18 ms | 2.156× | 0.000 | slower | 1.0783× |
| `fannkuch_redux/python` | 55.4 ms | 45.0 ms | 1.229× | 0.000 | slower | 0.7246× |
| `fannkuch_redux/haskell` | 20.8 ms | 15.7 ms | 1.319× | 0.000 | slower | 0.9784× |
| `fannkuch_redux/ocaml` | 6.83 ms | 2.83 ms | 2.414× | 0.000 | slower | 1.0641× |
| `fannkuch_redux/koka` | 27.5 ms | 15.0 ms | 1.836× | 0.000 | slower | 1.0047× |
| `fannkuch_redux/erlang` | 139.8 ms | 86.8 ms | 1.612× | 0.000 | slower | 0.9641× |
| `fannkuch_redux/elixir` | 361.1 ms | 147.1 ms | 2.454× | 0.000 | slower | 1.0230× |
| `fannkuch_redux/go` | 5.07 ms | 2.66 ms | 1.906× | 0.000 | slower | 1.0676× |

Geomean of now / baseline: 1.610×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 48 | 55 | -12.73% |
| `aether_dups` | 10 | 11 | -9.09% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12444 | 6653 | +87.04% |
| `compiler_allocs` | 2126302 | 1968933 | +7.99% |
| `core_size` | 627 | 639 | -1.88% |
| `core_unsolved_types` | 5 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 2423838 | 22680739 | -89.31% |
| `vm_instructions` | 39156768 | 40635247 | -3.64% |
<!-- fannkuch-redux-report:end -->

## Spectral Norm

The Benchmarks Game's spectral-norm: ten rounds of the power method on AᵀA, where
A(i, j) = 1 / ((i + j)(i + j + 1) / 2 + i + 1), with the vectors in Float arrays. It prints
the norm's nine rounded decimals as a whole number, as nbody does. Flux has no Int to
Float conversion, so its loops carry each index as a Float too.

Sources:

- `benchmarks/flux/spectral_norm.flx`
- `benchmarks/rust/spectral_norm.rs`
- `benchmarks/go/spectral_norm/main.go`
- `benchmarks/haskell/spectral-norm.hs`
- `benchmarks/ocaml/spectral_norm.ml`
- `benchmarks/koka/spectral-norm.kk`
- `benchmarks/python/spectral_norm.py`
- `benchmarks/erlang/spectral_norm.erl`
- `benchmarks/elixir/spectral_norm.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench spectral_norm
```

Latest report:

<!-- spectral-norm-report:start -->
# Spectral Norm Benchmark Report

- Generated: 2027-01-02 13:33 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `spectral_norm/flux` | 889.3 ms | 2.61 ms | 887.3 ms | 892.2 ms | 9.0 MiB | 16.76 G | 101.05× |
| `spectral_norm/flux-native` | 8.80 ms | 2.82 ms | 7.88 ms | 25.8 ms | 1.8 MiB | 124.1 M | 1.00× |
| `spectral_norm/rust` | 4.85 ms | 4.87 ms | 3.77 ms | 38.6 ms | 1.6 MiB | 25.7 M | 0.55× |
| `spectral_norm/python` | 145.2 ms | 3.57 ms | 142.3 ms | 159.3 ms | 13.9 MiB | 2.58 G | 16.49× |
| `spectral_norm/haskell` | 21.4 ms | 3.55 ms | 17.1 ms | 38.5 ms | 11.0 MiB | 107.6 M | 2.43× |
| `spectral_norm/ocaml` | 11.2 ms | 2.41 ms | 9.96 ms | 25.5 ms | 4.5 MiB | 123.6 M | 1.27× |
| `spectral_norm/koka` | 9.63 ms | 1.12 ms | 8.72 ms | 14.8 ms | 2.6 MiB | 140.4 M | 1.09× |
| `spectral_norm/erlang` | 159.2 ms | 9.43 ms | 146.4 ms | 175.3 ms | 60.0 MiB | 1.83 G | 18.09× |
| `spectral_norm/elixir` | 375.6 ms | 19.3 ms | 358.1 ms | 418.5 ms | 67.6 MiB | 2.93 G | 42.68× |
| `spectral_norm/go` | 5.63 ms | 2.57 ms | 4.81 ms | 23.0 ms | 4.1 MiB | 42.8 M | 0.64× |

VM / native: 101.05×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/spectral_norm.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `spectral_norm/flux` | 889.3 ms | 968.5 ms | 0.918× | 0.081 | within noise | 0.5708× |
| `spectral_norm/flux-native` | 8.80 ms | 12.6 ms | 0.698× | 0.000 | faster | 0.3068× |
| `spectral_norm/rust` | 4.85 ms | 1.85 ms | 2.618× | 0.000 | slower | 1.0730× |
| `spectral_norm/python` | 145.2 ms | 137.9 ms | 1.053× | 0.000 | slower | 0.7136× |
| `spectral_norm/haskell` | 21.4 ms | 16.0 ms | 1.333× | 0.000 | slower | 0.9822× |
| `spectral_norm/ocaml` | 11.2 ms | 5.91 ms | 1.893× | 0.000 | slower | 1.0225× |
| `spectral_norm/koka` | 9.63 ms | 5.46 ms | 1.763× | 0.000 | slower | 1.0094× |
| `spectral_norm/erlang` | 159.2 ms | 90.0 ms | 1.768× | 0.000 | slower | 0.9779× |
| `spectral_norm/elixir` | 375.6 ms | 154.9 ms | 2.425× | 0.000 | slower | 1.0059× |
| `spectral_norm/go` | 5.63 ms | 2.49 ms | 2.265× | 0.000 | slower | 1.0482× |

Geomean of now / baseline: 1.543×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 60 | 66 | -9.09% |
| `aether_dups` | 5 | 6 | -16.67% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12360 | 6546 | +88.82% |
| `compiler_allocs` | 2126894 | 1965044 | +8.24% |
| `core_size` | 713 | 725 | -1.66% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 1610309 | 22526384 | -92.85% |
| `vm_instructions` | 69046345 | 70653225 | -2.27% |
<!-- spectral-norm-report:end -->

## Mandelbrot

The Benchmarks Game's mandelbrot: an n × n grid over [−1.5, 0.5] × [−1, 1], 50
iterations a point, packed eight pixels to a byte. It prints a hash of the bytes in place
of the PBM file. All of its work is Float arithmetic in a loop.

Sources:

- `benchmarks/flux/mandelbrot.flx`
- `benchmarks/rust/mandelbrot.rs`
- `benchmarks/go/mandelbrot/main.go`
- `benchmarks/haskell/mandelbrot.hs`
- `benchmarks/ocaml/mandelbrot.ml`
- `benchmarks/koka/mandelbrot.kk`
- `benchmarks/python/mandelbrot.py`
- `benchmarks/erlang/mandelbrot.erl`
- `benchmarks/elixir/mandelbrot.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench mandelbrot
```

Latest report:

<!-- mandelbrot-report:start -->
# Mandelbrot Benchmark Report

- Generated: 2027-01-02 13:34 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 280 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `mandelbrot/flux` | 1.060 s | 12.5 ms | 1.051 s | 1.074 s | 8.9 MiB | 19.37 G | 115.78× |
| `mandelbrot/flux-native` | 9.15 ms | 3.29 ms | 7.31 ms | 27.7 ms | 1.7 MiB | 40.1 M | 1.00× |
| `mandelbrot/rust` | 8.00 ms | 1.21 ms | 7.33 ms | 16.1 ms | 1.5 MiB | 38.2 M | 0.87× |
| `mandelbrot/python` | 145.8 ms | 1.21 ms | 142.8 ms | 148.0 ms | 13.6 MiB | 2.61 G | 15.92× |
| `mandelbrot/haskell` | 21.7 ms | 4.50 ms | 17.7 ms | 44.9 ms | 11.0 MiB | 98.4 M | 2.37× |
| `mandelbrot/ocaml` | 9.61 ms | 0.86 ms | 8.79 ms | 14.8 ms | 4.3 MiB | 68.3 M | 1.05× |
| `mandelbrot/koka` | 9.03 ms | 2.29 ms | 7.91 ms | 21.4 ms | 2.6 MiB | 55.7 M | 0.99× |
| `mandelbrot/erlang` | 160.0 ms | 6.24 ms | 152.1 ms | 173.1 ms | 60.2 MiB | 2.10 G | 17.47× |
| `mandelbrot/elixir` | 430.9 ms | 47.5 ms | 387.9 ms | 521.4 ms | 67.7 MiB | 3.18 G | 47.07× |
| `mandelbrot/go` | 9.00 ms | 2.01 ms | 8.05 ms | 18.6 ms | 4.0 MiB | 45.8 M | 0.98× |

VM / native: 115.78×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/mandelbrot.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `mandelbrot/flux` | 1.060 s | 1.064 s | 0.996× | 1.000 | within noise | 0.6900× |
| `mandelbrot/flux-native` | 9.15 ms | 3.81 ms | 2.400× | 0.000 | slower | 1.0507× |
| `mandelbrot/rust` | 8.00 ms | 3.48 ms | 2.298× | 0.000 | slower | 1.0483× |
| `mandelbrot/python` | 145.8 ms | 153.4 ms | 0.950× | 0.000 | faster | 0.6112× |
| `mandelbrot/haskell` | 21.7 ms | 15.7 ms | 1.387× | 0.000 | slower | 0.9845× |
| `mandelbrot/ocaml` | 9.61 ms | 4.34 ms | 2.218× | 0.000 | slower | 1.0419× |
| `mandelbrot/koka` | 9.03 ms | 3.77 ms | 2.393× | 0.000 | slower | 1.0563× |
| `mandelbrot/erlang` | 160.0 ms | 104.9 ms | 1.525× | 0.000 | slower | 0.9699× |
| `mandelbrot/elixir` | 430.9 ms | 166.6 ms | 2.587× | 0.000 | slower | 1.0316× |
| `mandelbrot/go` | 9.00 ms | 4.01 ms | 2.245× | 0.000 | slower | 1.0427× |

Geomean of now / baseline: 1.792×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 40 | 46 | -13.04% |
| `aether_dups` | 1 | 2 | -50.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12589 | 6573 | +91.53% |
| `compiler_allocs` | 2133887 | 1969823 | +8.33% |
| `core_size` | 668 | 680 | -1.76% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 1019 | 4145790 | -99.98% |
| `vm_instructions` | 81922677 | 83913468 | -2.37% |
<!-- mandelbrot-report:end -->

## FASTA

The Benchmarks Game's fasta: an ALU repeat and two random sequences, from the reference
programs' linear congruential generator, printed 60 characters a line. Each random line is
built from one-character strings and joined. Flux keeps the generator's seed as a Float,
since it has no Int to Float conversion; every value the seed takes is exact.

Sources:

- `benchmarks/flux/fasta.flx`
- `benchmarks/rust/fasta.rs`
- `benchmarks/go/fasta/main.go`
- `benchmarks/haskell/fasta.hs`
- `benchmarks/ocaml/fasta.ml`
- `benchmarks/koka/fasta.kk`
- `benchmarks/python/fasta.py`
- `benchmarks/erlang/fasta.erl`
- `benchmarks/elixir/fasta.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench fasta
```

Latest report:

<!-- fasta-report:start -->
# FASTA Benchmark Report

- Generated: 2027-01-02 13:34 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 40000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `fasta/flux` | 679.2 ms | 4.39 ms | 672.7 ms | 682.2 ms | 9.4 MiB | 11.60 G | 12.07× |
| `fasta/flux-native` | 56.3 ms | 1.34 ms | 53.7 ms | 59.3 ms | 1.7 MiB | 656.1 M | 1.00× |
| `fasta/rust` | 9.11 ms | 0.34 ms | 8.63 ms | 10.0 ms | 1.5 MiB | 33.6 M | 0.16× |
| `fasta/python` | 60.9 ms | 3.51 ms | 57.3 ms | 74.3 ms | 13.8 MiB | 739.3 M | 1.08× |
| `fasta/haskell` | 22.7 ms | 4.63 ms | 18.4 ms | 33.0 ms | 11.4 MiB | 140.4 M | 0.40× |
| `fasta/ocaml` | 13.9 ms | 1.08 ms | 13.4 ms | 21.2 ms | 4.2 MiB | 158.2 M | 0.25× |
| `fasta/koka` | 15.0 ms | 0.59 ms | 14.3 ms | 17.6 ms | 2.7 MiB | 144.7 M | 0.27× |
| `fasta/erlang` | 131.4 ms | 7.50 ms | 124.4 ms | 153.8 ms | 70.2 MiB | 1.57 G | 2.33× |
| `fasta/elixir` | 377.4 ms | 47.9 ms | 342.1 ms | 483.0 ms | 75.6 MiB | 2.60 G | 6.71× |
| `fasta/go` | 10.7 ms | 4.17 ms | 8.75 ms | 33.1 ms | 3.8 MiB | 41.3 M | 0.19× |

VM / native: 12.07×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/fasta.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `fasta/flux` | 679.2 ms | 856.2 ms | 0.793× | 0.052 | within noise | 0.4695× |
| `fasta/flux-native` | 56.3 ms | 21.8 ms | 2.584× | 0.000 | slower | 1.2599× |
| `fasta/rust` | 9.11 ms | 4.29 ms | 2.124× | 0.000 | slower | 1.1137× |
| `fasta/python` | 60.9 ms | 51.7 ms | 1.178× | 0.000 | slower | 0.6022× |
| `fasta/haskell` | 22.7 ms | 16.2 ms | 1.400× | 0.000 | slower | 0.9925× |
| `fasta/ocaml` | 13.9 ms | 8.32 ms | 1.673× | 0.000 | slower | 1.0213× |
| `fasta/koka` | 15.0 ms | 8.61 ms | 1.740× | 0.000 | slower | 1.0332× |
| `fasta/erlang` | 131.4 ms | 87.3 ms | 1.505× | 0.000 | slower | 0.9491× |
| `fasta/elixir` | 377.4 ms | 142.7 ms | 2.645× | 0.000 | slower | 1.0123× |
| `fasta/go` | 10.7 ms | 4.93 ms | 2.162× | 0.000 | slower | 1.1209× |

Geomean of now / baseline: 1.681×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 44 | 56 | -21.43% |
| `aether_dups` | 6 | 7 | -14.29% |
| `aether_reuses` | 1 | 1 | +0.00% |
| `bytecode_bytes` | 12957 | 6940 | +86.70% |
| `compiler_allocs` | 2139404 | 1981162 | +7.99% |
| `core_size` | 537 | 549 | -2.19% |
| `core_unsolved_types` | 5 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 2950475 | 34624613 | -91.48% |
| `vm_instructions` | 49253878 | 50234645 | -1.95% |
<!-- fasta-report:end -->

## K-Nucleotide

The Benchmarks Game's k-nucleotide: every substring of length 1, 2, 3, 4, 6, 12 and 18 of
a DNA sequence, counted in a map keyed by string. The reference programs read fasta's
output; this one builds its sequence with fasta's generator. It prints counts where the
originals print percentages. On the VM each substring copies the whole sequence
(KI-289), so the VM's time grows with the square of the length.

Sources:

- `benchmarks/flux/k_nucleotide.flx`
- `benchmarks/rust/k_nucleotide.rs`
- `benchmarks/go/k_nucleotide/main.go`
- `benchmarks/haskell/k-nucleotide.hs`
- `benchmarks/ocaml/k_nucleotide.ml`
- `benchmarks/koka/k-nucleotide.kk`
- `benchmarks/python/k_nucleotide.py`
- `benchmarks/erlang/k_nucleotide.erl`
- `benchmarks/elixir/k_nucleotide.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench k_nucleotide
```

Latest report:

<!-- k-nucleotide-report:start -->
# K-Nucleotide Benchmark Report

- Generated: 2027-01-02 13:35 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 20000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `k_nucleotide/flux` | 1.932 s | 20.0 ms | 1.918 s | 1.955 s | 12.7 MiB | 41.91 G | 49.68× |
| `k_nucleotide/flux-native` | 38.9 ms | 3.64 ms | 37.3 ms | 59.1 ms | 4.6 MiB | 502.2 M | 1.00× |
| `k_nucleotide/rust` | 8.32 ms | 2.19 ms | 7.02 ms | 17.9 ms | 3.4 MiB | 65.2 M | 0.21× |
| `k_nucleotide/python` | 38.7 ms | 4.74 ms | 35.3 ms | 62.9 ms | 15.9 MiB | 415.0 M | 0.99× |
| `k_nucleotide/haskell` | 37.8 ms | 4.14 ms | 32.0 ms | 53.0 ms | 14.5 MiB | 321.8 M | 0.97× |
| `k_nucleotide/ocaml` | 20.7 ms | 1.01 ms | 19.7 ms | 25.8 ms | 8.1 MiB | 244.3 M | 0.53× |
| `k_nucleotide/koka` | 46.3 ms | 5.45 ms | 44.0 ms | 72.7 ms | 5.7 MiB | 704.1 M | 1.19× |
| `k_nucleotide/erlang` | 169.7 ms | 18.3 ms | 144.7 ms | 210.0 ms | 69.9 MiB | 1.82 G | 4.37× |
| `k_nucleotide/elixir` | 380.0 ms | 12.7 ms | 364.9 ms | 394.3 ms | 80.0 MiB | 2.80 G | 9.77× |
| `k_nucleotide/go` | 8.58 ms | 5.62 ms | 7.02 ms | 42.4 ms | 8.4 MiB | 71.8 M | 0.22× |

VM / native: 49.68×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/k_nucleotide.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `k_nucleotide/flux` | 1.932 s | 1.795 s | 1.076× | 0.081 | within noise | 0.8369× |
| `k_nucleotide/flux-native` | 38.9 ms | 23.8 ms | 1.632× | 0.000 | slower | 0.9802× |
| `k_nucleotide/rust` | 8.32 ms | 3.65 ms | 2.281× | 0.000 | slower | 1.0238× |
| `k_nucleotide/python` | 38.7 ms | 28.8 ms | 1.344× | 0.000 | slower | 0.7294× |
| `k_nucleotide/haskell` | 37.8 ms | 28.8 ms | 1.311× | 0.000 | slower | 0.9923× |
| `k_nucleotide/ocaml` | 20.7 ms | 11.5 ms | 1.792× | 0.000 | slower | 1.0427× |
| `k_nucleotide/koka` | 46.3 ms | 28.0 ms | 1.651× | 0.000 | slower | 0.9992× |
| `k_nucleotide/erlang` | 169.7 ms | 97.1 ms | 1.748× | 0.000 | slower | 0.9755× |
| `k_nucleotide/elixir` | 380.0 ms | 151.5 ms | 2.509× | 0.000 | slower | 1.0133× |
| `k_nucleotide/go` | 8.58 ms | 4.29 ms | 2.000× | 0.000 | slower | 1.0368× |

Geomean of now / baseline: 1.684×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 2 | 2 | +0.00% |
| `aether_drops` | 71 | 84 | -15.48% |
| `aether_dups` | 8 | 9 | -11.11% |
| `aether_reuses` | 2 | 2 | +0.00% |
| `bytecode_bytes` | 13541 | 7415 | +82.62% |
| `compiler_allocs` | 2206998 | 2054315 | +7.43% |
| `core_size` | 780 | 792 | -1.52% |
| `core_unsolved_types` | 8 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 3509272 | 9816169 | -64.25% |
| `vm_instructions` | 9214610 | 9920230 | -7.11% |
<!-- k-nucleotide-report:end -->

## Countdown

effect-handlers-bench's `countdown`: a parameterized `State` handler holds a counter.
The loop reads it with `get`, then writes it one lower with `set`, until it reads 0, so
each turn performs twice. Both clauses resume as their last act. The direct-style twin
passes the counter as the loop's parameter. Natively that loop compiles to almost
nothing, so the native effect overhead is mostly the cost of the handler.

The suite runs it at `n` = 200,000,000. That takes about 15 s natively, so the full size
is 20,000,000.

Sources:

- `benchmarks/flux/countdown.flx`
- `benchmarks/flux/countdown_direct.flx`
- `benchmarks/rust/countdown.rs`
- `benchmarks/go/countdown/main.go`
- `benchmarks/haskell/countdown.hs`
- `benchmarks/ocaml/countdown.ml`
- `benchmarks/python/countdown.py`
- `benchmarks/erlang/countdown.erl`
- `benchmarks/elixir/countdown.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench countdown
```

Latest report:

<!-- countdown-report:start -->
# Countdown Benchmark Report

- Generated: 2027-01-02 13:36 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `countdown/flux` | 935.6 ms | 15.6 ms | 924.1 ms | 953.4 ms | 8.8 MiB | 17.93 G | 23.98× |
| `countdown/flux-direct` | 121.8 ms | 8.23 ms | 118.7 ms | 159.3 ms | 8.6 MiB | 2.44 G | 3.12× |
| `countdown/flux-native` | 39.0 ms | 3.07 ms | 37.7 ms | 58.4 ms | 1.7 MiB | 681.7 M | 1.00× |
| `countdown/flux-native-direct` | 4.15 ms | 5.28 ms | 2.64 ms | 40.3 ms | 1.7 MiB | 15.4 M | 0.11× |
| `countdown/rust` | 3.35 ms | 2.14 ms | 2.51 ms | 17.7 ms | 1.5 MiB | 14.1 M | 0.09× |
| `countdown/python` | 52.7 ms | 9.27 ms | 46.5 ms | 88.1 ms | 13.5 MiB | 774.5 M | 1.35× |
| `countdown/haskell` | 20.6 ms | 1.82 ms | 16.1 ms | 24.2 ms | 11.0 MiB | 50.6 M | 0.53× |
| `countdown/ocaml` | 78.5 ms | 1.09 ms | 76.6 ms | 81.5 ms | 4.4 MiB | 561.1 M | 2.01× |
| `countdown/koka` | 20.4 ms | 3.77 ms | 19.3 ms | 46.2 ms | 2.5 MiB | 355.6 M | 0.52× |
| `countdown/erlang` | 120.5 ms | 12.3 ms | 110.0 ms | 170.1 ms | 60.3 MiB | 1.47 G | 3.09× |
| `countdown/elixir` | 341.9 ms | 13.9 ms | 326.7 ms | 363.5 ms | 67.3 MiB | 2.46 G | 8.76× |
| `countdown/go` | 4.87 ms | 6.13 ms | 3.76 ms | 47.3 ms | 4.0 MiB | 22.3 M | 0.12× |

VM / native: 23.98×

Effect overhead (with handlers / direct style): VM 7.68×, native 9.40×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/countdown.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `countdown/flux` | 935.6 ms | 1.298 s | 0.721× | 0.081 | within noise | 0.5071× |
| `countdown/flux-direct` | 121.8 ms | 212.3 ms | 0.574× | 0.000 | faster | 0.4005× |
| `countdown/flux-native` | 39.0 ms | 23.7 ms | 1.645× | 0.000 | slower | 0.9416× |
| `countdown/flux-native-direct` | 4.15 ms | 1.18 ms | 3.514× | 0.000 | slower | 1.1081× |
| `countdown/rust` | 3.35 ms | 1.13 ms | 2.981× | 0.000 | slower | 1.1196× |
| `countdown/python` | 52.7 ms | 47.7 ms | 1.105× | 0.000 | slower | 0.6097× |
| `countdown/haskell` | 20.6 ms | 18.4 ms | 1.117× | 0.000 | slower | 0.9645× |
| `countdown/ocaml` | 78.5 ms | 46.5 ms | 1.690× | 0.000 | slower | 1.0051× |
| `countdown/koka` | 20.4 ms | 11.1 ms | 1.843× | 0.000 | slower | 1.0082× |
| `countdown/erlang` | 120.5 ms | 73.3 ms | 1.645× | 0.000 | slower | 0.9634× |
| `countdown/elixir` | 341.9 ms | 131.6 ms | 2.598× | 0.000 | slower | 1.0171× |
| `countdown/go` | 4.87 ms | 2.00 ms | 2.435× | 0.000 | slower | 1.0870× |

Geomean of now / baseline: 1.602×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 31 | 38 | -18.42% |
| `aether_dups` | 3 | 4 | -25.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 11958 | 6120 | +95.39% |
| `compiler_allocs` | 2057189 | 1900289 | +8.26% |
| `core_size` | 225 | 239 | -5.86% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 18000982 | 48002993 | -62.50% |
| `vm_instructions` | 38003743 | 40001901 | -5.00% |
<!-- countdown-report:end -->

## Iterator

effect-handlers-bench's `iterator`: the values from 0 to `n` are emitted one at a time
through an `Emit` effect, and a parameterized handler adds each into its state. Flux can't
read a handler's state after the `handle`, so a second operation, `total`, reads the sum
back: one perform more than the suite's other versions. The clauses resume as their last
act. The direct-style twin adds the range into an accumulator. The full size is the
suite's `n` = 40,000,000, whose sum is 800000020000000.

Sources:

- `benchmarks/flux/iterator.flx`
- `benchmarks/flux/iterator_direct.flx`
- `benchmarks/rust/iterator.rs`
- `benchmarks/go/iterator/main.go`
- `benchmarks/haskell/iterator.hs`
- `benchmarks/ocaml/iterator.ml`
- `benchmarks/python/iterator.py`
- `benchmarks/erlang/iterator.erl`
- `benchmarks/elixir/iterator.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench iterator
```

Latest report:

<!-- iterator-report:start -->
# Iterator Benchmark Report

- Generated: 2027-01-02 13:36 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `iterator/flux` | 593.6 ms | 1.49 ms | 591.3 ms | 595.3 ms | 8.7 MiB | 11.94 G | 25.77× |
| `iterator/flux-direct` | 177.5 ms | 3.36 ms | 175.2 ms | 189.3 ms | 8.6 MiB | 3.62 G | 7.71× |
| `iterator/flux-native` | 23.0 ms | 5.44 ms | 21.0 ms | 50.3 ms | 1.7 MiB | 417.6 M | 1.00× |
| `iterator/flux-native-direct` | 4.10 ms | 0.73 ms | 3.28 ms | 6.47 ms | 1.7 MiB | 17.8 M | 0.18× |
| `iterator/rust` | 3.39 ms | 0.33 ms | 2.88 ms | 4.67 ms | 1.5 MiB | 16.6 M | 0.15× |
| `iterator/python` | 82.4 ms | 0.96 ms | 80.9 ms | 85.2 ms | 13.5 MiB | 1.55 G | 3.58× |
| `iterator/haskell` | 20.5 ms | 1.23 ms | 16.1 ms | 23.2 ms | 11.0 MiB | 54.6 M | 0.89× |
| `iterator/ocaml` | 41.2 ms | 0.34 ms | 40.6 ms | 42.0 ms | 4.4 MiB | 314.8 M | 1.79× |
| `iterator/koka` | 12.8 ms | 0.30 ms | 12.4 ms | 13.5 ms | 2.5 MiB | 241.5 M | 0.56× |
| `iterator/erlang` | 133.4 ms | 16.8 ms | 114.2 ms | 167.4 ms | 60.0 MiB | 1.51 G | 5.79× |
| `iterator/elixir` | 354.6 ms | 15.7 ms | 335.4 ms | 377.3 ms | 67.6 MiB | 2.50 G | 15.40× |
| `iterator/go` | 4.66 ms | 3.64 ms | 3.78 ms | 29.9 ms | 3.9 MiB | 26.3 M | 0.20× |

VM / native: 25.77×

Effect overhead (with handlers / direct style): VM 3.34×, native 5.61×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/iterator.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `iterator/flux` | 593.6 ms | 1.033 s | 0.575× | 0.037 | faster | 0.4365× |
| `iterator/flux-direct` | 177.5 ms | 268.3 ms | 0.662× | 0.000 | faster | 0.4607× |
| `iterator/flux-native` | 23.0 ms | 12.4 ms | 1.855× | 0.000 | slower | 1.0656× |
| `iterator/flux-native-direct` | 4.10 ms | 1.16 ms | 3.544× | 0.000 | slower | 1.2818× |
| `iterator/rust` | 3.39 ms | 1.32 ms | 2.571× | 0.000 | slower | 1.1010× |
| `iterator/python` | 82.4 ms | 75.1 ms | 1.097× | 0.000 | slower | 0.7655× |
| `iterator/haskell` | 20.5 ms | 18.5 ms | 1.111× | 0.000 | slower | 0.9662× |
| `iterator/ocaml` | 41.2 ms | 27.0 ms | 1.526× | 0.000 | slower | 1.0086× |
| `iterator/koka` | 12.8 ms | 8.67 ms | 1.480× | 0.000 | slower | 0.8794× |
| `iterator/erlang` | 133.4 ms | 75.3 ms | 1.772× | 0.000 | slower | 0.9805× |
| `iterator/elixir` | 354.6 ms | 131.6 ms | 2.695× | 0.000 | slower | 1.0284× |
| `iterator/go` | 4.66 ms | 2.01 ms | 2.323× | 0.000 | slower | 1.0716× |

Geomean of now / baseline: 1.553×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 30 | 38 | -21.05% |
| `aether_dups` | 2 | 3 | -33.33% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 11979 | 6144 | +94.97% |
| `compiler_allocs` | 2060851 | 1903159 | +8.29% |
| `core_size` | 255 | 269 | -5.20% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 10000988 | 32003027 | -68.75% |
| `vm_instructions` | 28003768 | 34001929 | -17.64% |
<!-- iterator-report:end -->

## Counter

Koka's `counter` (`test/bench/koka/counter.kk`): a parameterized `State` handler holds a
value that the loop reads with `get` and writes one lower with `set`, while the loop
counts its own steps in a parameter, so it prints the starting value. It differs from
countdown in that second value, carried through the loop beside the handler's. The
direct-style twin carries both as parameters.

Koka runs it at 100,100,100. That takes about 8 s natively, so the full size is
20,000,000.

Sources:

- `benchmarks/flux/counter.flx`
- `benchmarks/flux/counter_direct.flx`
- `benchmarks/rust/counter.rs`
- `benchmarks/go/counter/main.go`
- `benchmarks/haskell/counter.hs`
- `benchmarks/ocaml/counter.ml`
- `benchmarks/python/counter.py`
- `benchmarks/erlang/counter.erl`
- `benchmarks/elixir/counter.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench counter
```

Latest report:

<!-- counter-report:start -->
# Counter Benchmark Report

- Generated: 2027-01-02 13:37 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `counter/flux` | 978.3 ms | 4.38 ms | 974.2 ms | 982.9 ms | 8.8 MiB | 19.06 G | 24.83× |
| `counter/flux-direct` | 173.5 ms | 1.37 ms | 171.6 ms | 177.9 ms | 8.6 MiB | 3.51 G | 4.40× |
| `counter/flux-native` | 39.4 ms | 5.67 ms | 37.2 ms | 62.7 ms | 1.7 MiB | 693.6 M | 1.00× |
| `counter/flux-native-direct` | 3.42 ms | 3.29 ms | 2.53 ms | 24.4 ms | 1.7 MiB | 15.3 M | 0.09× |
| `counter/rust` | 2.90 ms | 0.45 ms | 2.53 ms | 4.28 ms | 1.5 MiB | 14.1 M | 0.07× |
| `counter/python` | 66.7 ms | 7.42 ms | 63.0 ms | 107.7 ms | 13.5 MiB | 1.18 G | 1.69× |
| `counter/haskell` | 20.3 ms | 1.50 ms | 16.1 ms | 22.3 ms | 11.0 MiB | 52.5 M | 0.51× |
| `counter/ocaml` | 77.8 ms | 0.51 ms | 77.1 ms | 80.0 ms | 4.4 MiB | 565.0 M | 1.97× |
| `counter/koka` | 19.6 ms | 0.29 ms | 19.1 ms | 20.6 ms | 2.5 MiB | 363.6 M | 0.50× |
| `counter/erlang` | 120.3 ms | 6.92 ms | 112.3 ms | 141.6 ms | 60.1 MiB | 1.48 G | 3.05× |
| `counter/elixir` | 376.7 ms | 40.8 ms | 335.6 ms | 465.4 ms | 67.7 MiB | 2.53 G | 9.56× |
| `counter/go` | 4.95 ms | 0.43 ms | 4.35 ms | 7.26 ms | 3.9 MiB | 24.3 M | 0.13× |

VM / native: 24.83×

Effect overhead (with handlers / direct style): VM 5.64×, native 11.52×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/counter.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `counter/flux` | 978.3 ms | 1.345 s | 0.727× | 0.081 | within noise | 0.5126× |
| `counter/flux-direct` | 173.5 ms | 261.5 ms | 0.663× | 0.000 | faster | 0.4666× |
| `counter/flux-native` | 39.4 ms | 24.4 ms | 1.611× | 0.000 | slower | 0.9528× |
| `counter/flux-native-direct` | 3.42 ms | 1.19 ms | 2.878× | 0.000 | slower | 1.1044× |
| `counter/rust` | 2.90 ms | 1.09 ms | 2.668× | 0.000 | slower | 1.1219× |
| `counter/python` | 66.7 ms | 72.0 ms | 0.926× | 0.000 | faster | 0.6131× |
| `counter/haskell` | 20.3 ms | 18.3 ms | 1.107× | 0.000 | slower | 0.9647× |
| `counter/ocaml` | 77.8 ms | 46.9 ms | 1.659× | 0.000 | slower | 1.0050× |
| `counter/koka` | 19.6 ms | 11.2 ms | 1.759× | 0.000 | slower | 1.0081× |
| `counter/erlang` | 120.3 ms | 73.8 ms | 1.629× | 0.000 | slower | 0.9726× |
| `counter/elixir` | 376.7 ms | 131.9 ms | 2.856× | 0.000 | slower | 1.0447× |
| `counter/go` | 4.95 ms | 2.00 ms | 2.475× | 0.000 | slower | 1.0767× |

Geomean of now / baseline: 1.559×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 31 | 38 | -18.42% |
| `aether_dups` | 3 | 4 | -25.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 11965 | 6133 | +95.09% |
| `compiler_allocs` | 2058826 | 1901612 | +8.27% |
| `core_size` | 240 | 254 | -5.51% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 18000982 | 48002996 | -62.50% |
| `vm_instructions` | 42003744 | 44001904 | -4.54% |
<!-- counter-report:end -->

## Generator

effect-handlers-bench's `generator`: a tree of height `n`, whose two subtrees are the same
tree, is walked in order, and each value is yielded through a `Yield` effect. The clause
doesn't resume. It returns the value with a thunk that calls `resume`, so the walk
becomes a stream of continuations, each resumed after its clause has returned, and `sum`
pulls it to the end. It prints 2^(n+1) − n − 2. The direct-style twin sums the tree in a
walk. OCaml's port keeps each continuation in a thunk the same way.

The suite's height of 25, whose sum is 67108837, takes about 4.4 s natively, so the full
size is 23, whose sum is 16777191.

Sources:

- `benchmarks/flux/generator.flx`
- `benchmarks/flux/generator_direct.flx`
- `benchmarks/rust/generator.rs`
- `benchmarks/go/generator/main.go`
- `benchmarks/haskell/generator.hs`
- `benchmarks/ocaml/generator.ml`
- `benchmarks/python/generator.py`
- `benchmarks/erlang/generator.erl`
- `benchmarks/elixir/generator.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench generator
```

Latest report:

<!-- generator-report:start -->
# Generator Benchmark Report

- Generated: 2027-01-02 13:37 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 17 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `generator/flux` | 262.8 ms | 25.7 ms | 251.4 ms | 339.3 ms | 9.3 MiB | 3.75 G | 14.04× |
| `generator/flux-direct` | 39.5 ms | 11.8 ms | 34.4 ms | 97.7 ms | 8.7 MiB | 509.8 M | 2.11× |
| `generator/flux-native` | 18.7 ms | 4.48 ms | 16.9 ms | 44.5 ms | 1.7 MiB | 254.9 M | 1.00× |
| `generator/flux-native-direct` | 5.16 ms | 5.63 ms | 3.13 ms | 31.2 ms | 1.7 MiB | 18.0 M | 0.28× |
| `generator/rust` | 4.84 ms | 8.20 ms | 3.13 ms | 61.6 ms | 1.6 MiB | 16.1 M | 0.26× |
| `generator/python` | 32.4 ms | 9.37 ms | 27.0 ms | 75.4 ms | 13.5 MiB | 263.7 M | 1.73× |
| `generator/haskell` | 19.2 ms | 2.33 ms | 16.0 ms | 29.2 ms | 11.0 MiB | 53.6 M | 1.03× |
| `generator/ocaml` | 9.62 ms | 2.74 ms | 8.53 ms | 28.4 ms | 4.4 MiB | 46.4 M | 0.51× |
| `generator/koka` | 28.8 ms | 13.6 ms | 23.7 ms | 106.8 ms | 2.6 MiB | 333.2 M | 1.54× |
| `generator/erlang` | 134.3 ms | 13.9 ms | 109.5 ms | 170.6 ms | 60.0 MiB | 1.48 G | 7.17× |
| `generator/elixir` | 432.7 ms | 68.8 ms | 342.1 ms | 535.6 ms | 67.5 MiB | 2.50 G | 23.11× |
| `generator/go` | 6.08 ms | 2.10 ms | 4.41 ms | 18.8 ms | 3.9 MiB | 22.2 M | 0.33× |

VM / native: 14.04×

Effect overhead (with handlers / direct style): VM 6.66×, native 3.63×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/generator.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `generator/flux` | 262.8 ms | 310.6 ms | 0.846× | 0.002 | faster | 0.5165× |
| `generator/flux-direct` | 39.5 ms | 93.6 ms | 0.422× | 0.000 | faster | 0.2676× |
| `generator/flux-native` | 18.7 ms | 9.94 ms | 1.884× | 0.000 | slower | 0.9830× |
| `generator/flux-native-direct` | 5.16 ms | 1.28 ms | 4.037× | 0.000 | slower | 1.1232× |
| `generator/rust` | 4.84 ms | 1.20 ms | 4.023× | 0.000 | slower | 1.1103× |
| `generator/python` | 32.4 ms | 23.6 ms | 1.370× | 0.000 | slower | 0.6240× |
| `generator/haskell` | 19.2 ms | 19.1 ms | 1.006× | 0.021 | slower | 0.9657× |
| `generator/ocaml` | 9.62 ms | 4.92 ms | 1.956× | 0.000 | slower | 1.0585× |
| `generator/koka` | 28.8 ms | 14.2 ms | 2.028× | 0.000 | slower | 0.9556× |
| `generator/erlang` | 134.3 ms | 72.7 ms | 1.847× | 0.000 | slower | 0.9875× |
| `generator/elixir` | 432.7 ms | 127.8 ms | 3.385× | 0.000 | slower | 1.0518× |
| `generator/go` | 6.08 ms | 1.66 ms | 3.659× | 0.000 | slower | 1.0998× |

Geomean of now / baseline: 1.825×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 33 | 42 | -21.43% |
| `aether_dups` | 3 | 4 | -25.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12118 | 6280 | +92.96% |
| `compiler_allocs` | 2072166 | 1918748 | +8.00% |
| `core_size` | 297 | 311 | -4.50% |
| `core_unsolved_types` | 8 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 1663549 | 9792108 | -83.01% |
| `vm_instructions` | 5640060 | 5769289 | -2.24% |
<!-- generator-report:end -->

## Triples

effect-handlers-bench's `triples`: the strictly decreasing triples `i > j > k` that sum to
`n` are found through two effects. `choice(n)` performs `Flip.flip` and returns `n` or tries
`n - 1`, and performs `Fail.fail` when it runs out; three choices make a triple, and one with
the wrong sum fails. The `Flip` handler resumes twice, adding both branches mod 1000000007,
and the `Fail` handler, inside it, gives 0. The program prints the sum of the triples' hashes,
`(53i + 2809j + 148877k)` mod 1000000007. Flux operations aren't polymorphic, so `fail`
returns an `Int`, and the hash is taken inside the handled code rather than of a returned
tuple. The direct-style twin visits the same triples in loops. OCaml's continuations are
one-shot, so its port follows the twin too. The full size is the suite's `n` = 300, whose
answer is 460212934.

Sources:

- `benchmarks/flux/triples.flx`
- `benchmarks/flux/triples_direct.flx`
- `benchmarks/rust/triples.rs`
- `benchmarks/go/triples/main.go`
- `benchmarks/haskell/triples.hs`
- `benchmarks/ocaml/triples.ml`
- `benchmarks/python/triples.py`
- `benchmarks/erlang/triples.erl`
- `benchmarks/elixir/triples.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench triples
```

Latest report:

<!-- triples-report:start -->
# Triples Benchmark Report

- Generated: 2027-01-02 13:38 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `triples/flux` | 1.463 s | 7.58 ms | 1.457 s | 1.471 s | 8.7 MiB | 24.12 G | 8.68× |
| `triples/flux-direct` | 210.0 ms | 6.60 ms | 205.2 ms | 226.6 ms | 8.7 MiB | 4.38 G | 1.25× |
| `triples/flux-native` | 168.6 ms | 16.2 ms | 159.7 ms | 212.3 ms | 1.8 MiB | 2.64 G | 1.00× |
| `triples/flux-native-direct` | 8.40 ms | 8.33 ms | 3.82 ms | 36.4 ms | 1.7 MiB | 24.9 M | 0.05× |
| `triples/rust` | 6.86 ms | 4.39 ms | 3.83 ms | 28.2 ms | 1.5 MiB | 23.7 M | 0.04× |
| `triples/python` | 44.9 ms | 7.39 ms | 39.7 ms | 83.9 ms | 13.5 MiB | 540.4 M | 0.27× |
| `triples/haskell` | 19.0 ms | 2.05 ms | 16.2 ms | 30.9 ms | 11.0 MiB | 57.6 M | 0.11× |
| `triples/ocaml` | 4.66 ms | 0.61 ms | 4.16 ms | 8.27 ms | 2.2 MiB | 42.0 M | 0.03× |
| `triples/koka` | 327.0 ms | 1.15 ms | 325.2 ms | 328.4 ms | 2.5 MiB | 5.37 G | 1.94× |
| `triples/erlang` | 126.7 ms | 10.2 ms | 112.8 ms | 155.0 ms | 60.2 MiB | 1.49 G | 0.75× |
| `triples/elixir` | 371.4 ms | 29.6 ms | 338.0 ms | 424.2 ms | 67.2 MiB | 2.54 G | 2.20× |
| `triples/go` | 5.34 ms | 0.60 ms | 4.78 ms | 8.04 ms | 4.0 MiB | 38.4 M | 0.03× |

VM / native: 8.68×

Effect overhead (with handlers / direct style): VM 6.97×, native 20.06×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/triples.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `triples/flux` | 1.463 s | 1.375 s | 1.064× | 0.081 | within noise | 0.6700× |
| `triples/flux-direct` | 210.0 ms | 293.2 ms | 0.716× | 0.000 | faster | 0.5081× |
| `triples/flux-native` | 168.6 ms | 101.2 ms | 1.665× | 0.000 | slower | 0.9987× |
| `triples/flux-native-direct` | 8.40 ms | 1.69 ms | 4.976× | 0.000 | slower | 1.0663× |
| `triples/rust` | 6.86 ms | 1.58 ms | 4.338× | 0.000 | slower | 1.0743× |
| `triples/python` | 44.9 ms | 47.1 ms | 0.952× | 0.000 | faster | 0.4494× |
| `triples/haskell` | 19.0 ms | 18.8 ms | 1.011× | 0.915 | within noise | 0.9672× |
| `triples/ocaml` | 4.66 ms | 2.18 ms | 2.139× | 0.000 | slower | 1.0665× |
| `triples/koka` | 327.0 ms | 205.1 ms | 1.594× | 0.000 | slower | 0.9502× |
| `triples/erlang` | 126.7 ms | 72.8 ms | 1.741× | 0.000 | slower | 0.9713× |
| `triples/elixir` | 371.4 ms | 128.5 ms | 2.891× | 0.000 | slower | 1.0505× |
| `triples/go` | 5.34 ms | 2.22 ms | 2.405× | 0.000 | slower | 1.0492× |

Geomean of now / baseline: 1.791×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 32 | 42 | -23.81% |
| `aether_dups` | 2 | 3 | -33.33% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12064 | 6217 | +94.05% |
| `compiler_allocs` | 2070761 | 1912919 | +8.25% |
| `core_size` | 332 | 344 | -3.49% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 14682553 | 36041566 | -59.26% |
| `vm_instructions` | 48105627 | 46770285 | +2.86% |
<!-- triples-report:end -->

## Tree Explore

effect-handlers-bench's `tree_explore`: every path from the root of a tree of height `n`,
whose two subtrees are the same tree, is explored by a `Choose` handler that resumes twice
and concatenates both branches' results. Before each step down, a state becomes
`operator(state, value)`, where `operator(x, y)` is `|x − 503y + 37|` mod 1009, and each path's
result is `operator` folded back up the path. The exploration runs ten times, each starting
from the previous run's maximum. Koka keeps the state in a `var`; here it is a parameterized
`St` handler around the `Choose` one. As proposal 0169 says, a handler outside the resumed
continuation keeps its state across the branches, so both give the same answers. `++` is
`concat`, and the list a path gives is built in a function of its own, `one`, since a
`handle` around `[explore(t)]` itself is rejected (KI-239). The direct-style twin threads
the state by hand and expands each choice into its two branches' results. OCaml's
continuations are one-shot, so its port follows the twin too. The full size is the suite's
height of 16, whose answer is 1005.

Sources:

- `benchmarks/flux/tree_explore.flx`
- `benchmarks/flux/tree_explore_direct.flx`
- `benchmarks/rust/tree_explore.rs`
- `benchmarks/go/tree_explore/main.go`
- `benchmarks/haskell/tree-explore.hs`
- `benchmarks/ocaml/tree_explore.ml`
- `benchmarks/python/tree_explore.py`
- `benchmarks/erlang/tree_explore.erl`
- `benchmarks/elixir/tree_explore.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench tree_explore
```

Latest report:

<!-- tree-explore-report:start -->
# Tree Explore Benchmark Report

- Generated: 2027-01-02 13:39 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 11 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `tree_explore/flux` | 349.0 ms | 1.00 ms | 346.9 ms | 350.0 ms | 9.7 MiB | 5.90 G | 31.36× |
| `tree_explore/flux-direct` | 350.5 ms | 2.93 ms | 347.5 ms | 356.1 ms | 9.4 MiB | 6.13 G | 31.49× |
| `tree_explore/flux-native` | 11.1 ms | 0.69 ms | 10.6 ms | 14.5 ms | 1.8 MiB | 133.4 M | 1.00× |
| `tree_explore/flux-native-direct` | 7.01 ms | 0.31 ms | 6.61 ms | 7.98 ms | 1.8 MiB | 58.2 M | 0.63× |
| `tree_explore/rust` | 4.69 ms | 0.55 ms | 3.95 ms | 6.12 ms | 1.8 MiB | 41.6 M | 0.42× |
| `tree_explore/python` | 45.6 ms | 3.08 ms | 42.6 ms | 57.4 ms | 13.7 MiB | 551.7 M | 4.10× |
| `tree_explore/haskell` | 18.7 ms | 0.68 ms | 16.2 ms | 20.9 ms | 10.9 MiB | 102.0 M | 1.68× |
| `tree_explore/ocaml` | 5.16 ms | 0.48 ms | 4.69 ms | 6.49 ms | 4.5 MiB | 44.2 M | 0.46× |
| `tree_explore/koka` | 9.44 ms | 0.54 ms | 8.82 ms | 11.1 ms | 2.6 MiB | 110.7 M | 0.85× |
| `tree_explore/erlang` | 125.8 ms | 12.7 ms | 113.5 ms | 179.4 ms | 60.3 MiB | 1.50 G | 11.30× |
| `tree_explore/elixir` | 356.6 ms | 17.2 ms | 338.4 ms | 389.1 ms | 67.1 MiB | 2.55 G | 32.04× |
| `tree_explore/go` | 4.70 ms | 0.43 ms | 4.12 ms | 5.91 ms | 6.1 MiB | 32.5 M | 0.42× |

VM / native: 31.36×

Effect overhead (with handlers / direct style): VM 1.00×, native 1.59×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/tree_explore.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `tree_explore/flux` | 349.0 ms | 765.7 ms | 0.456× | 0.019 | faster | 0.2852× |
| `tree_explore/flux-direct` | 350.5 ms | 529.8 ms | 0.662× | 0.004 | faster | 0.4031× |
| `tree_explore/flux-native` | 11.1 ms | 5.77 ms | 1.928× | 0.000 | slower | 1.0456× |
| `tree_explore/flux-native-direct` | 7.01 ms | 3.55 ms | 1.974× | 0.000 | slower | 1.0157× |
| `tree_explore/rust` | 4.69 ms | 1.91 ms | 2.450× | 0.000 | slower | 1.0793× |
| `tree_explore/python` | 45.6 ms | 41.1 ms | 1.108× | 0.000 | slower | 0.6079× |
| `tree_explore/haskell` | 18.7 ms | 18.4 ms | 1.015× | 0.632 | within noise | 0.9862× |
| `tree_explore/ocaml` | 5.16 ms | 2.34 ms | 2.206× | 0.000 | slower | 1.0603× |
| `tree_explore/koka` | 9.44 ms | 4.99 ms | 1.892× | 0.000 | slower | 1.0030× |
| `tree_explore/erlang` | 125.8 ms | 74.1 ms | 1.698× | 0.000 | slower | 0.9835× |
| `tree_explore/elixir` | 356.6 ms | 132.7 ms | 2.687× | 0.000 | slower | 1.0444× |
| `tree_explore/go` | 4.70 ms | 2.06 ms | 2.279× | 0.000 | slower | 1.0627× |

Geomean of now / baseline: 1.507×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 36 | 46 | -21.74% |
| `aether_dups` | 9 | 11 | -18.18% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12293 | 6458 | +90.35% |
| `compiler_allocs` | 2092161 | 1937697 | +7.97% |
| `core_size` | 423 | 437 | -3.20% |
| `core_unsolved_types` | 5 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 1428895 | 29684938 | -95.19% |
| `vm_instructions` | 23733389 | 28339077 | -16.25% |
<!-- tree-explore-report:end -->

## Parsing Dollars

effect-handlers-bench's `parsing_dollars`: the input is `n` lines, line `i` holding `i`
dollars, read one char at a time. The parser counts each line's dollars and emits the count.
A `Read` handler with two counters makes the chars, and past the last line its clause
performs `Stop`, which a handler outside it catches without resuming. An `Emit` handler
outside both sums the counts, so the program prints `n(n+1)/2`. There are about `n²/2`
reads, each resumed once as the clause's last act. Koka's `sum` returns its `var` after the
action; here a second operation, `total`, reads the sum back, and the two counters are one
tuple state. `stop` returns an `Int`, since Flux operations aren't polymorphic and a clause
that doesn't resume can't give back unit (KI-242). The handled call is `start()`, a
function of its own around `parse(0)`, since a `handle` around a call with an argument,
under a clause that performs, is rejected (KI-239). The direct-style twin makes each char
from the counters where it reads it. OCaml's port uses OCaml 5's effect handlers, as the
suite's does, with `stop` an exception. The suite's 20,000 lines take about 9 s natively,
so the full size is 8,000 lines, whose answer is 32004000.

Sources:

- `benchmarks/flux/parsing_dollars.flx`
- `benchmarks/flux/parsing_dollars_direct.flx`
- `benchmarks/rust/parsing_dollars.rs`
- `benchmarks/go/parsing_dollars/main.go`
- `benchmarks/haskell/parsing-dollars.hs`
- `benchmarks/ocaml/parsing_dollars.ml`
- `benchmarks/python/parsing_dollars.py`
- `benchmarks/erlang/parsing_dollars.erl`
- `benchmarks/elixir/parsing_dollars.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench parsing_dollars
```

Latest report:

<!-- parsing-dollars-report:start -->
# Parsing Dollars Benchmark Report

- Generated: 2027-01-02 13:39 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 1500 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `parsing_dollars/flux` | 603.6 ms | 3.29 ms | 601.0 ms | 608.4 ms | 8.9 MiB | 11.16 G | 26.50× |
| `parsing_dollars/flux-direct` | 248.1 ms | 2.74 ms | 244.2 ms | 253.0 ms | 8.7 MiB | 5.03 G | 10.90× |
| `parsing_dollars/flux-native` | 22.8 ms | 1.85 ms | 21.4 ms | 32.8 ms | 1.7 MiB | 390.0 M | 1.00× |
| `parsing_dollars/flux-native-direct` | 2.97 ms | 0.19 ms | 2.64 ms | 3.63 ms | 1.7 MiB | 15.4 M | 0.13× |
| `parsing_dollars/rust` | 3.15 ms | 1.53 ms | 2.61 ms | 13.5 ms | 1.5 MiB | 14.1 M | 0.14× |
| `parsing_dollars/python` | 49.1 ms | 1.92 ms | 46.7 ms | 56.1 ms | 13.5 MiB | 763.0 M | 2.16× |
| `parsing_dollars/haskell` | 18.6 ms | 1.36 ms | 15.9 ms | 22.9 ms | 11.0 MiB | 51.2 M | 0.82× |
| `parsing_dollars/ocaml` | 25.3 ms | 0.43 ms | 24.9 ms | 27.4 ms | 4.4 MiB | 189.9 M | 1.11× |
| `parsing_dollars/koka` | 19.2 ms | 0.59 ms | 18.5 ms | 21.3 ms | 2.5 MiB | 312.0 M | 0.84× |
| `parsing_dollars/erlang` | 121.0 ms | 5.82 ms | 112.3 ms | 141.6 ms | 60.1 MiB | 1.49 G | 5.32× |
| `parsing_dollars/elixir` | 396.8 ms | 28.8 ms | 356.8 ms | 442.1 ms | 67.0 MiB | 2.50 G | 17.43× |
| `parsing_dollars/go` | 4.90 ms | 0.54 ms | 4.35 ms | 7.24 ms | 4.0 MiB | 35.5 M | 0.22× |

VM / native: 26.50×

Effect overhead (with handlers / direct style): VM 2.43×, native 7.68×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/parsing_dollars.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `parsing_dollars/flux` | 603.6 ms | 725.6 ms | 0.832× | 0.030 | faster | 0.5153× |
| `parsing_dollars/flux-direct` | 248.1 ms | 339.4 ms | 0.731× | 0.000 | faster | 0.5114× |
| `parsing_dollars/flux-native` | 22.8 ms | 13.0 ms | 1.754× | 0.000 | slower | 1.0039× |
| `parsing_dollars/flux-native-direct` | 2.97 ms | 1.17 ms | 2.531× | 0.000 | slower | 1.1066× |
| `parsing_dollars/rust` | 3.15 ms | 1.07 ms | 2.934× | 0.000 | slower | 1.1245× |
| `parsing_dollars/python` | 49.1 ms | 62.7 ms | 0.783× | 0.000 | faster | 0.4818× |
| `parsing_dollars/haskell` | 18.6 ms | 18.5 ms | 1.007× | 0.056 | within noise | 0.9629× |
| `parsing_dollars/ocaml` | 25.3 ms | 15.9 ms | 1.589× | 0.000 | slower | 1.0138× |
| `parsing_dollars/koka` | 19.2 ms | 10.2 ms | 1.879× | 0.000 | slower | 1.0093× |
| `parsing_dollars/erlang` | 121.0 ms | 74.2 ms | 1.632× | 0.000 | slower | 0.9694× |
| `parsing_dollars/elixir` | 396.8 ms | 132.3 ms | 3.000× | 0.000 | slower | 1.0285× |
| `parsing_dollars/go` | 4.90 ms | 2.13 ms | 2.303× | 0.000 | slower | 1.0591× |

Geomean of now / baseline: 1.562×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 33 | 40 | -17.50% |
| `aether_dups` | 4 | 5 | -20.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12153 | 6333 | +91.90% |
| `compiler_allocs` | 2077615 | 1920025 | +8.21% |
| `core_size` | 344 | 358 | -3.91% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 7899271 | 24825111 | -68.18% |
| `vm_instructions` | 34962080 | 42854003 | -18.42% |
<!-- parsing-dollars-report:end -->

## Recursive Fibonacci

effect-handlers-bench's `fibonacci_recursive`: `fib(42)` by double recursion, with no
effects. It measures the cost of calls in pure code, the baseline for the rest of the
effects group, so it has no direct-style twin. The suite's description gives each output
one number up, `fib(n + 1)`; its reference program, like these, starts from `fib(0) = 0`.

Sources:

- `benchmarks/flux/fibonacci_recursive.flx`
- `benchmarks/rust/fibonacci_recursive.rs`
- `benchmarks/go/fibonacci_recursive/main.go`
- `benchmarks/haskell/fibonacci-recursive.hs`
- `benchmarks/ocaml/fibonacci_recursive.ml`
- `benchmarks/python/fibonacci_recursive.py`
- `benchmarks/erlang/fibonacci_recursive.erl`
- `benchmarks/elixir/fibonacci_recursive.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench fibonacci_recursive
```

Latest report:

<!-- fibonacci-recursive-report:start -->
# Recursive Fibonacci Benchmark Report

- Generated: 2027-01-02 13:40 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 33 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `fibonacci_recursive/flux` | 1.309 s | 21.1 ms | 1.286 s | 1.328 s | 8.6 MiB | 23.29 G | 93.61× |
| `fibonacci_recursive/flux-native` | 14.0 ms | 1.25 ms | 13.1 ms | 21.5 ms | 1.7 MiB | 108.9 M | 1.00× |
| `fibonacci_recursive/rust` | 13.8 ms | 0.82 ms | 13.0 ms | 16.6 ms | 1.6 MiB | 113.3 M | 0.98× |
| `fibonacci_recursive/python` | 334.0 ms | 1.42 ms | 332.1 ms | 336.0 ms | 13.5 MiB | 6.44 G | 23.88× |
| `fibonacci_recursive/haskell` | 31.4 ms | 1.37 ms | 29.0 ms | 37.5 ms | 11.0 MiB | 249.3 M | 2.24× |
| `fibonacci_recursive/ocaml` | 22.9 ms | 2.15 ms | 21.7 ms | 36.5 ms | 2.2 MiB | 237.5 M | 1.63× |
| `fibonacci_recursive/koka` | 17.8 ms | 1.66 ms | 16.7 ms | 28.8 ms | 2.5 MiB | 254.0 M | 1.27× |
| `fibonacci_recursive/erlang` | 157.3 ms | 16.4 ms | 137.1 ms | 200.7 ms | 60.1 MiB | 1.83 G | 11.25× |
| `fibonacci_recursive/elixir` | 368.7 ms | 11.4 ms | 355.9 ms | 391.0 ms | 67.2 MiB | 2.78 G | 26.37× |
| `fibonacci_recursive/go` | 18.7 ms | 1.13 ms | 18.0 ms | 24.6 ms | 4.0 MiB | 208.5 M | 1.34× |

VM / native: 93.61×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/fibonacci_recursive.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `fibonacci_recursive/flux` | 1.309 s | 1.093 s | 1.198× | 0.081 | within noise | 0.7040× |
| `fibonacci_recursive/flux-native` | 14.0 ms | 6.23 ms | 2.246× | 0.000 | slower | 1.0149× |
| `fibonacci_recursive/rust` | 13.8 ms | 6.11 ms | 2.255× | 0.000 | slower | 1.0146× |
| `fibonacci_recursive/python` | 334.0 ms | 481.6 ms | 0.693× | 0.002 | faster | 0.4629× |
| `fibonacci_recursive/haskell` | 31.4 ms | 18.4 ms | 1.706× | 0.000 | slower | 0.9934× |
| `fibonacci_recursive/ocaml` | 22.9 ms | 9.98 ms | 2.289× | 0.000 | slower | 1.0114× |
| `fibonacci_recursive/koka` | 17.8 ms | 8.97 ms | 1.985× | 0.000 | slower | 0.9272× |
| `fibonacci_recursive/erlang` | 157.3 ms | 84.4 ms | 1.864× | 0.000 | slower | 0.9993× |
| `fibonacci_recursive/elixir` | 368.7 ms | 142.5 ms | 2.586× | 0.000 | slower | 1.0224× |
| `fibonacci_recursive/go` | 18.7 ms | 10.0 ms | 1.870× | 0.000 | slower | 1.0090× |

Geomean of now / baseline: 1.765×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 30 | 36 | -16.67% |
| `aether_dups` | 0 | 1 | -100.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 11936 | 6091 | +95.96% |
| `compiler_allocs` | 2055498 | 1897280 | +8.34% |
| `core_size` | 239 | 251 | -4.78% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 976 | 2975 | -67.19% |
| `vm_instructions` | 141743840 | 141741998 | +0.00% |
<!-- fibonacci-recursive-report:end -->

## Product with Early Exit

effect-handlers-bench's `product_early`: the product of [1000, 999, …, 0], left through
an `Abort` effect at the first zero, whose clause returns without resuming. That runs
100,000 times. The direct-style twin returns 0 at the zero and multiplies it back up
through the 1000 frames above.

Natively, each `handle` whose clause doesn't resume leaves stack behind, so about a
million turns crash ([KI-230](../docs/known_issues_resolved.md#ki-230)); the suite's 100,000 run.

Sources:

- `benchmarks/flux/product_early.flx`
- `benchmarks/flux/product_early_direct.flx`
- `benchmarks/rust/product_early.rs`
- `benchmarks/go/product_early/main.go`
- `benchmarks/haskell/product-early.hs`
- `benchmarks/ocaml/product_early.ml`
- `benchmarks/python/product_early.py`
- `benchmarks/erlang/product_early.erl`
- `benchmarks/elixir/product_early.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench product_early
```

Latest report:

<!-- product-early-report:start -->
# Product with Early Exit Benchmark Report

- Generated: 2027-01-02 13:40 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `product_early/flux` | 344.3 ms | 2.76 ms | 342.4 ms | 350.5 ms | 8.9 MiB | 6.68 G | 21.62× |
| `product_early/flux-direct` | 403.5 ms | 4.07 ms | 400.1 ms | 412.1 ms | 8.8 MiB | 7.68 G | 25.34× |
| `product_early/flux-native` | 15.9 ms | 0.95 ms | 15.2 ms | 20.7 ms | 1.7 MiB | 50.8 M | 1.00× |
| `product_early/flux-native-direct` | 5.65 ms | 0.86 ms | 5.03 ms | 11.0 ms | 1.7 MiB | 27.6 M | 0.35× |
| `product_early/rust` | 3.04 ms | 0.60 ms | 2.59 ms | 5.26 ms | 1.6 MiB | 14.6 M | 0.19× |
| `product_early/python` | 130.3 ms | 15.6 ms | 112.0 ms | 187.3 ms | 13.7 MiB | 1.55 G | 8.18× |
| `product_early/haskell` | 20.4 ms | 4.09 ms | 17.9 ms | 31.2 ms | 11.0 MiB | 134.8 M | 1.28× |
| `product_early/ocaml` | 10.9 ms | 1.88 ms | 9.51 ms | 23.3 ms | 44.1 MiB | 75.4 M | 0.68× |
| `product_early/koka` | 36.9 ms | 0.71 ms | 35.8 ms | 39.0 ms | 2.6 MiB | 403.9 M | 2.32× |
| `product_early/erlang` | 136.3 ms | 6.72 ms | 127.3 ms | 151.9 ms | 60.0 MiB | 1.52 G | 8.56× |
| `product_early/elixir` | 373.4 ms | 35.9 ms | 344.9 ms | 432.7 ms | 67.9 MiB | 2.57 G | 23.45× |
| `product_early/go` | 13.2 ms | 5.18 ms | 10.7 ms | 39.9 ms | 4.1 MiB | 45.8 M | 0.83× |

VM / native: 21.62×

Effect overhead (with handlers / direct style): VM 0.85×, native 2.82×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/product_early.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `product_early/flux` | 344.3 ms | 471.4 ms | 0.730× | 0.002 | faster | 0.4546× |
| `product_early/flux-direct` | 403.5 ms | 503.8 ms | 0.801× | 0.006 | faster | 0.4822× |
| `product_early/flux-native` | 15.9 ms | 11.6 ms | 1.369× | 0.000 | slower | 1.0316× |
| `product_early/flux-native-direct` | 5.65 ms | 2.62 ms | 2.159× | 0.000 | slower | 1.0584× |
| `product_early/rust` | 3.04 ms | 1.12 ms | 2.722× | 0.000 | slower | 1.1203× |
| `product_early/python` | 130.3 ms | 136.7 ms | 0.953× | 0.000 | faster | 0.5437× |
| `product_early/haskell` | 20.4 ms | 17.6 ms | 1.160× | 0.000 | slower | 0.9860× |
| `product_early/ocaml` | 10.9 ms | 5.62 ms | 1.934× | 0.000 | slower | 1.0500× |
| `product_early/koka` | 36.9 ms | 27.8 ms | 1.328× | 0.000 | slower | 0.9275× |
| `product_early/erlang` | 136.3 ms | 83.0 ms | 1.643× | 0.000 | slower | 0.9749× |
| `product_early/elixir` | 373.4 ms | 140.7 ms | 2.655× | 0.000 | slower | 1.0463× |
| `product_early/go` | 13.2 ms | 7.55 ms | 1.754× | 0.000 | slower | 1.0440× |

Geomean of now / baseline: 1.471×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 1 | 1 | +0.00% |
| `aether_drops` | 31 | 37 | -16.22% |
| `aether_dups` | 1 | 2 | -50.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12051 | 6209 | +94.09% |
| `compiler_allocs` | 2067657 | 1910236 | +8.24% |
| `core_size` | 298 | 310 | -3.87% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 19989 | 18059999 | -99.89% |
| `vm_instructions` | 38094755 | 38098913 | -0.01% |
<!-- product-early-report:end -->

## Non-Tail Resume

effect-handlers-bench's `resume_nontail`: `operator(i)` is performed for `i` from `n`
down to 1, and each clause combines its argument with what the resume returns, so the
resumes nest `n` deep. That runs 1000 times, each run starting from the last one's
result. The direct-style twin does the same combining after a call returns.

The full size is the suite's `n` = 10,000. The smoke size is 400, which keeps a VM run
to a few seconds.

Sources:

- `benchmarks/flux/resume_nontail.flx`
- `benchmarks/flux/resume_nontail_direct.flx`
- `benchmarks/rust/resume_nontail.rs`
- `benchmarks/go/resume_nontail/main.go`
- `benchmarks/haskell/resume-nontail.hs`
- `benchmarks/ocaml/resume_nontail.ml`
- `benchmarks/python/resume_nontail.py`
- `benchmarks/erlang/resume_nontail.erl`
- `benchmarks/elixir/resume_nontail.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench resume_nontail
```

Latest report:

<!-- resume-nontail-report:start -->
# Non-Tail Resume Benchmark Report

- Generated: 2027-01-02 13:41 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 400 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `resume_nontail/flux` | 242.5 ms | 2.78 ms | 237.2 ms | 246.2 ms | 8.9 MiB | 4.26 G | 7.76× |
| `resume_nontail/flux-direct` | 99.2 ms | 1.22 ms | 97.5 ms | 103.4 ms | 8.7 MiB | 1.94 G | 3.17× |
| `resume_nontail/flux-native` | 31.3 ms | 2.67 ms | 29.8 ms | 45.6 ms | 1.8 MiB | 392.4 M | 1.00× |
| `resume_nontail/flux-native-direct` | 6.26 ms | 0.37 ms | 5.86 ms | 7.53 ms | 1.7 MiB | 38.6 M | 0.20× |
| `resume_nontail/rust` | 5.45 ms | 0.39 ms | 5.04 ms | 7.25 ms | 1.6 MiB | 25.0 M | 0.17× |
| `resume_nontail/python` | 62.3 ms | 3.53 ms | 56.1 ms | 69.6 ms | 13.5 MiB | 836.7 M | 1.99× |
| `resume_nontail/haskell` | 18.2 ms | 0.58 ms | 16.5 ms | 20.0 ms | 11.0 MiB | 59.4 M | 0.58× |
| `resume_nontail/ocaml` | 16.7 ms | 0.34 ms | 16.0 ms | 17.9 ms | 4.4 MiB | 93.1 M | 0.53× |
| `resume_nontail/koka` | 33.5 ms | 0.38 ms | 33.0 ms | 34.6 ms | 2.5 MiB | 554.9 M | 1.07× |
| `resume_nontail/erlang` | 124.5 ms | 16.3 ms | 112.9 ms | 191.0 ms | 60.2 MiB | 1.50 G | 3.99× |
| `resume_nontail/elixir` | 345.3 ms | 16.2 ms | 324.8 ms | 372.6 ms | 67.1 MiB | 2.48 G | 11.05× |
| `resume_nontail/go` | 7.29 ms | 2.77 ms | 5.64 ms | 24.7 ms | 4.0 MiB | 30.6 M | 0.23× |

VM / native: 7.76×

Effect overhead (with handlers / direct style): VM 2.44×, native 4.99×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/resume_nontail.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `resume_nontail/flux` | 242.5 ms | 292.3 ms | 0.830× | 0.000 | faster | 0.5390× |
| `resume_nontail/flux-direct` | 99.2 ms | 138.6 ms | 0.716× | 0.000 | faster | 0.5550× |
| `resume_nontail/flux-native` | 31.3 ms | 19.3 ms | 1.617× | 0.000 | slower | 1.0124× |
| `resume_nontail/flux-native-direct` | 6.26 ms | 3.52 ms | 1.779× | 0.000 | slower | 1.2585× |
| `resume_nontail/rust` | 5.45 ms | 2.99 ms | 1.820× | 0.000 | slower | 1.0675× |
| `resume_nontail/python` | 62.3 ms | 62.6 ms | 0.996× | 0.072 | within noise | 0.5838× |
| `resume_nontail/haskell` | 18.2 ms | 18.3 ms | 0.994× | 0.000 | faster | 0.9684× |
| `resume_nontail/ocaml` | 16.7 ms | 10.1 ms | 1.657× | 0.000 | slower | 1.0284× |
| `resume_nontail/koka` | 33.5 ms | 24.2 ms | 1.382× | 0.000 | slower | 0.9314× |
| `resume_nontail/erlang` | 124.5 ms | 75.0 ms | 1.660× | 0.000 | slower | 0.9769× |
| `resume_nontail/elixir` | 345.3 ms | 133.1 ms | 2.594× | 0.000 | slower | 1.0225× |
| `resume_nontail/go` | 7.29 ms | 3.65 ms | 1.998× | 0.000 | slower | 1.0617× |

Geomean of now / baseline: 1.408×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 33 | 39 | -15.38% |
| `aether_dups` | 2 | 4 | -50.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12017 | 6179 | +94.48% |
| `compiler_allocs` | 2066114 | 1908695 | +8.25% |
| `core_size` | 293 | 307 | -4.56% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 2806996 | 9217000 | -69.55% |
| `vm_instructions` | 11227736 | 11226894 | +0.01% |
<!-- resume-nontail-report:end -->

## N-Queens by Choice

effect-handlers-bench's `nqueens`, named apart from the core `nqueens`: each column's row
comes from a `pick` effect whose clause resumes once for every row, a clash `fail`s
without resuming, and the handler counts the placements that reach the last column, 14,200
on a board of 12. The direct-style twin searches the same tree with a loop over the rows.
OCaml 5's continuations resume at most once, so its port is direct style too.

Sources:

- `benchmarks/flux/nqueens_choice.flx`
- `benchmarks/flux/nqueens_choice_direct.flx`
- `benchmarks/rust/nqueens_choice.rs`
- `benchmarks/go/nqueens_choice/main.go`
- `benchmarks/haskell/nqueens-choice.hs`
- `benchmarks/ocaml/nqueens_choice.ml`
- `benchmarks/python/nqueens_choice.py`
- `benchmarks/erlang/nqueens_choice.erl`
- `benchmarks/elixir/nqueens_choice.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench nqueens_choice
```

Latest report:

<!-- nqueens-choice-report:start -->
# N-Queens by Choice Benchmark Report

- Generated: 2027-01-02 13:41 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 10 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `nqueens_choice/flux` | 639.9 ms | 1.67 ms | 638.3 ms | 642.2 ms | 9.3 MiB | 10.51 G | 24.48× |
| `nqueens_choice/flux-direct` | 366.0 ms | 12.1 ms | 356.2 ms | 392.6 ms | 8.8 MiB | 6.64 G | 14.00× |
| `nqueens_choice/flux-native` | 26.1 ms | 4.24 ms | 24.6 ms | 52.8 ms | 1.7 MiB | 402.4 M | 1.00× |
| `nqueens_choice/flux-native-direct` | 6.82 ms | 1.24 ms | 6.14 ms | 14.6 ms | 1.7 MiB | 44.5 M | 0.26× |
| `nqueens_choice/rust` | 6.32 ms | 0.41 ms | 5.91 ms | 8.13 ms | 1.6 MiB | 45.6 M | 0.24× |
| `nqueens_choice/python` | 69.1 ms | 1.95 ms | 66.9 ms | 77.7 ms | 13.5 MiB | 945.8 M | 2.64× |
| `nqueens_choice/haskell` | 18.5 ms | 0.88 ms | 16.4 ms | 21.4 ms | 11.0 MiB | 99.7 M | 0.71× |
| `nqueens_choice/ocaml` | 7.11 ms | 0.42 ms | 6.50 ms | 8.21 ms | 3.0 MiB | 49.9 M | 0.27× |
| `nqueens_choice/koka` | 45.1 ms | 0.33 ms | 44.4 ms | 46.0 ms | 2.6 MiB | 691.9 M | 1.73× |
| `nqueens_choice/erlang` | 127.7 ms | 7.10 ms | 115.2 ms | 143.9 ms | 60.1 MiB | 1.53 G | 4.88× |
| `nqueens_choice/elixir` | 389.2 ms | 50.5 ms | 332.7 ms | 471.4 ms | 67.5 MiB | 2.60 G | 14.89× |
| `nqueens_choice/go` | 7.04 ms | 3.10 ms | 5.93 ms | 27.2 ms | 4.5 MiB | 39.5 M | 0.27× |

VM / native: 24.48×

Effect overhead (with handlers / direct style): VM 1.75×, native 3.83×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/nqueens_choice.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `nqueens_choice/flux` | 639.9 ms | 672.3 ms | 0.952× | 0.030 | faster | 0.5691× |
| `nqueens_choice/flux-direct` | 366.0 ms | 482.8 ms | 0.758× | 0.002 | faster | 0.4650× |
| `nqueens_choice/flux-native` | 26.1 ms | 15.9 ms | 1.639× | 0.000 | slower | 1.0150× |
| `nqueens_choice/flux-native-direct` | 6.82 ms | 3.48 ms | 1.960× | 0.000 | slower | 0.9897× |
| `nqueens_choice/rust` | 6.32 ms | 3.27 ms | 1.932× | 0.000 | slower | 1.1104× |
| `nqueens_choice/python` | 69.1 ms | 75.1 ms | 0.920× | 0.000 | faster | 0.5023× |
| `nqueens_choice/haskell` | 18.5 ms | 18.1 ms | 1.020× | 0.738 | within noise | 0.9833× |
| `nqueens_choice/ocaml` | 7.11 ms | 3.79 ms | 1.873× | 0.000 | slower | 1.0547× |
| `nqueens_choice/koka` | 45.1 ms | 27.0 ms | 1.670× | 0.000 | slower | 0.9674× |
| `nqueens_choice/erlang` | 127.7 ms | 75.7 ms | 1.686× | 0.000 | slower | 0.9900× |
| `nqueens_choice/elixir` | 389.2 ms | 133.6 ms | 2.914× | 0.000 | slower | 1.0653× |
| `nqueens_choice/go` | 7.04 ms | 3.71 ms | 1.898× | 0.000 | slower | 1.0433× |

Geomean of now / baseline: 1.493×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 1 | 1 | +0.00% |
| `aether_drops` | 34 | 42 | -19.05% |
| `aether_dups` | 4 | 5 | -20.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12133 | 6292 | +92.83% |
| `compiler_allocs` | 2077759 | 1921051 | +8.16% |
| `core_size` | 366 | 378 | -3.17% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 2566291 | 18074806 | -85.80% |
| `vm_instructions` | 37574852 | 38665589 | -2.82% |
<!-- nqueens-choice-report:end -->

## Handler Sieve

effect-handlers-bench's `handler_sieve`: the sum of the primes below `n`. Each prime found
installs a handler for `prime`, so a number is tested by the handlers of every prime found
so far, newest first. A clause that finds no divisor forwards the test to the handler
outside it, and the outermost handler says the number is prime. The clause resumes once,
as its last act, so it runs at the perform (proposal 0205). The direct-style twin keeps
the primes in a list, newest first, and tests each number against them in the same order.
OCaml's port uses OCaml 5's handlers, since its clause resumes once.

The suite's `n` is 60,000, which takes about 12.5 s natively, so the full size is 20,000.
The smoke size is 6,000, which keeps a VM run to about a second.

Sources:

- `benchmarks/flux/handler_sieve.flx`
- `benchmarks/flux/handler_sieve_direct.flx`
- `benchmarks/rust/handler_sieve.rs`
- `benchmarks/go/handler_sieve/main.go`
- `benchmarks/haskell/handler-sieve.hs`
- `benchmarks/ocaml/handler_sieve.ml`
- `benchmarks/python/handler_sieve.py`
- `benchmarks/erlang/handler_sieve.erl`
- `benchmarks/elixir/handler_sieve.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench handler_sieve
```

Latest report:

<!-- handler-sieve-report:start -->
# Handler Sieve Benchmark Report

- Generated: 2027-01-02 13:42 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 6000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `handler_sieve/flux` | 978.5 ms | 31.0 ms | 958.7 ms | 1.014 s | 9.1 MiB | 17.69 G | 23.02× |
| `handler_sieve/flux-direct` | 340.2 ms | 24.2 ms | 328.4 ms | 394.7 ms | 8.7 MiB | 6.39 G | 8.00× |
| `handler_sieve/flux-native` | 42.5 ms | 5.27 ms | 40.4 ms | 74.6 ms | 2.0 MiB | 323.0 M | 1.00× |
| `handler_sieve/flux-native-direct` | 6.58 ms | 1.06 ms | 5.76 ms | 13.0 ms | 1.7 MiB | 55.7 M | 0.15× |
| `handler_sieve/rust` | 4.69 ms | 0.25 ms | 4.27 ms | 5.56 ms | 1.6 MiB | 31.9 M | 0.11× |
| `handler_sieve/python` | 64.8 ms | 3.61 ms | 61.3 ms | 79.1 ms | 13.6 MiB | 984.7 M | 1.52× |
| `handler_sieve/haskell` | 21.2 ms | 8.22 ms | 16.5 ms | 66.9 ms | 11.0 MiB | 164.8 M | 0.50× |
| `handler_sieve/ocaml` | 91.4 ms | 10.4 ms | 82.5 ms | 124.6 ms | 5.2 MiB | 367.9 M | 2.15× |
| `handler_sieve/koka` | 41.1 ms | 1.39 ms | 39.5 ms | 47.5 ms | 2.8 MiB | 331.5 M | 0.97× |
| `handler_sieve/erlang` | 146.7 ms | 16.3 ms | 125.1 ms | 180.3 ms | 59.9 MiB | 1.57 G | 3.45× |
| `handler_sieve/elixir` | 426.2 ms | 42.0 ms | 375.5 ms | 482.2 ms | 67.5 MiB | 2.59 G | 10.02× |
| `handler_sieve/go` | 6.29 ms | 1.38 ms | 5.27 ms | 13.9 ms | 4.0 MiB | 34.5 M | 0.15× |

VM / native: 23.02×

Effect overhead (with handlers / direct style): VM 2.88×, native 6.46×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/handler_sieve.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `handler_sieve/flux` | 978.5 ms | 751.7 ms | 1.302× | 0.052 | within noise | 0.7919× |
| `handler_sieve/flux-direct` | 340.2 ms | 521.4 ms | 0.652× | 0.006 | faster | 0.3937× |
| `handler_sieve/flux-native` | 42.5 ms | 29.7 ms | 1.434× | 0.000 | slower | 1.0057× |
| `handler_sieve/flux-native-direct` | 6.58 ms | 3.00 ms | 2.194× | 0.000 | slower | 1.0298× |
| `handler_sieve/rust` | 4.69 ms | 2.19 ms | 2.144× | 0.000 | slower | 1.0501× |
| `handler_sieve/python` | 64.8 ms | 51.6 ms | 1.257× | 0.000 | slower | 0.7560× |
| `handler_sieve/haskell` | 21.2 ms | 18.2 ms | 1.162× | 0.008 | slower | 0.9899× |
| `handler_sieve/ocaml` | 91.4 ms | 50.2 ms | 1.820× | 0.000 | slower | 1.0145× |
| `handler_sieve/koka` | 41.1 ms | 29.3 ms | 1.405× | 0.000 | slower | 1.0089× |
| `handler_sieve/erlang` | 146.7 ms | 75.6 ms | 1.939× | 0.000 | slower | 0.9908× |
| `handler_sieve/elixir` | 426.2 ms | 133.4 ms | 3.196× | 0.000 | slower | 1.0488× |
| `handler_sieve/go` | 6.29 ms | 2.70 ms | 2.328× | 0.000 | slower | 1.0618× |

Geomean of now / baseline: 1.612×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 38 | 46 | -17.39% |
| `aether_dups` | 2 | 3 | -33.33% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12011 | 6172 | +94.60% |
| `compiler_allocs` | 2065860 | 1906795 | +8.34% |
| `core_size` | 297 | 309 | -3.88% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 8886749 | 20004013 | -55.58% |
| `vm_instructions` | 26712070 | 22278836 | +19.90% |
<!-- handler-sieve-report:end -->

## Monadic State

Koka's `mstate`: `counter`'s state held by a handler whose clauses don't resume
straight away but give back a function of the state, which resumes and passes the state on.
So the resumes nest, one per perform, and the handler's result is a function that the
program calls with the starting value. It prints that value. The direct-style twin is
`counter`'s: the state is a parameter of the loop. OCaml's port uses OCaml 5's handlers,
since each clause resumes once.

Koka's 10,100 runs natively in milliseconds, so the full size is 300,000, about 0.06 s.
Natively 500,000 still runs, and 600,000 dies with SIGBUS, silently. The smoke
size is 200,000.

Sources:

- `benchmarks/flux/mstate.flx`
- `benchmarks/flux/mstate_direct.flx`
- `benchmarks/rust/mstate.rs`
- `benchmarks/go/mstate/main.go`
- `benchmarks/haskell/mstate.hs`
- `benchmarks/ocaml/mstate.ml`
- `benchmarks/python/mstate.py`
- `benchmarks/erlang/mstate.erl`
- `benchmarks/elixir/mstate.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench mstate
```

Latest report:

<!-- mstate-report:start -->
# Monadic State Benchmark Report

- Generated: 2027-01-02 13:43 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `mstate/flux` | 319.7 ms | 26.1 ms | 287.9 ms | 357.5 ms | 8.9 MiB | 4.44 G | 5.91× |
| `mstate/flux-direct` | 59.8 ms | 55.9 ms | 27.4 ms | 396.8 ms | 8.7 MiB | 430.9 M | 1.11× |
| `mstate/flux-native` | 54.1 ms | 15.1 ms | 39.5 ms | 105.2 ms | 88.8 MiB | 529.6 M | 1.00× |
| `mstate/flux-native-direct` | 5.27 ms | 9.21 ms | 2.84 ms | 50.5 ms | 1.7 MiB | 15.3 M | 0.10× |
| `mstate/rust` | 6.03 ms | 11.4 ms | 2.66 ms | 76.1 ms | 1.6 MiB | 14.1 M | 0.11× |
| `mstate/python` | 31.9 ms | 10.9 ms | 25.1 ms | 82.6 ms | 13.5 MiB | 242.7 M | 0.59× |
| `mstate/haskell` | 21.7 ms | 8.07 ms | 18.0 ms | 76.9 ms | 11.0 MiB | 45.5 M | 0.40× |
| `mstate/ocaml` | 23.1 ms | 15.2 ms | 18.3 ms | 121.1 ms | 4.4 MiB | 89.5 M | 0.43× |
| `mstate/koka` | 46.7 ms | 1.06 ms | 45.1 ms | 49.8 ms | 2.5 MiB | 754.1 M | 0.86× |
| `mstate/erlang` | 131.2 ms | 14.9 ms | 111.9 ms | 160.6 ms | 60.2 MiB | 1.46 G | 2.43× |
| `mstate/elixir` | 379.5 ms | 18.3 ms | 347.4 ms | 412.2 ms | 67.1 MiB | 2.50 G | 7.02× |
| `mstate/go` | 5.80 ms | 4.19 ms | 3.50 ms | 28.6 ms | 4.0 MiB | 19.0 M | 0.11× |

VM / native: 5.91×

Effect overhead (with handlers / direct style): VM 5.34×, native 10.26×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/mstate.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `mstate/flux` | 319.7 ms | 297.9 ms | 1.073× | 0.121 | within noise | 0.6134× |
| `mstate/flux-direct` | 59.8 ms | 74.8 ms | 0.800× | 0.000 | faster | 0.2942× |
| `mstate/flux-native` | 54.1 ms | 22.7 ms | 2.379× | 0.000 | slower | 1.0308× |
| `mstate/flux-native-direct` | 5.27 ms | 1.18 ms | 4.456× | 0.000 | slower | 1.1034× |
| `mstate/rust` | 6.03 ms | 1.09 ms | 5.538× | 0.000 | slower | 1.1224× |
| `mstate/python` | 31.9 ms | 19.4 ms | 1.645× | 0.000 | slower | 0.7186× |
| `mstate/haskell` | 21.7 ms | 18.8 ms | 1.151× | 0.000 | slower | 0.9623× |
| `mstate/ocaml` | 23.1 ms | 11.2 ms | 2.057× | 0.000 | slower | 1.0338× |
| `mstate/koka` | 46.7 ms | 27.6 ms | 1.692× | 0.000 | slower | 0.9423× |
| `mstate/erlang` | 131.2 ms | 73.2 ms | 1.792× | 0.000 | slower | 0.9791× |
| `mstate/elixir` | 379.5 ms | 129.8 ms | 2.924× | 0.000 | slower | 1.0461× |
| `mstate/go` | 5.80 ms | 1.54 ms | 3.776× | 0.000 | slower | 1.1206× |

Geomean of now / baseline: 2.080×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 37 | 44 | -15.91% |
| `aether_dups` | 3 | 4 | -25.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12003 | 6178 | +94.29% |
| `compiler_allocs` | 2064848 | 1910620 | +8.07% |
| `core_size` | 257 | 271 | -5.17% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 4200999 | 10003026 | -58.00% |
| `vm_instructions` | 6403758 | 7401922 | -13.49% |
<!-- mstate-report:end -->

## Recursive Ackermann

Sandmark's `rec_eff_ack`: `ack(3, n)`, with a handler installed around the inner recursive
call. The program installs a handler for an effect `E` that nothing performs, as
sandmark's `rec_eff_` programs do, so what it measures is the cost of installing one. The
direct-style twin is sandmark's `rec_seq_` program, the same recursion without handlers.
OCaml's port uses OCaml 5's handlers, as sandmark's does.

Each install copies the evidence vector, so its cost grows with the depth of the handlers
around it, and `ack(3, n)` recurses about 2^(n+3) deep. Natively `ack(3, 8)` takes about
13 s, so the full size is 7, far below sandmark's 11. The smoke size is 6.

Sources:

- `benchmarks/flux/rec_ack.flx`
- `benchmarks/flux/rec_ack_direct.flx`
- `benchmarks/rust/rec_ack.rs`
- `benchmarks/go/rec_ack/main.go`
- `benchmarks/haskell/rec-ack.hs`
- `benchmarks/ocaml/rec_ack.ml`
- `benchmarks/python/rec_ack.py`
- `benchmarks/erlang/rec_ack.erl`
- `benchmarks/elixir/rec_ack.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench rec_ack
```

Latest report:

<!-- rec-ack-report:start -->
# Recursive Ackermann Benchmark Report

- Generated: 2027-01-02 13:43 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 6 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_ack/flux` | 55.3 ms | 3.45 ms | 53.2 ms | 78.0 ms | 8.9 MiB | 915.1 M | 2.97× |
| `rec_ack/flux-direct` | 29.9 ms | 3.44 ms | 26.6 ms | 46.9 ms | 8.8 MiB | 417.4 M | 1.61× |
| `rec_ack/flux-native` | 18.6 ms | 21.5 ms | 6.55 ms | 86.8 ms | 1.8 MiB | 70.0 M | 1.00× |
| `rec_ack/flux-native-direct` | 6.60 ms | 9.11 ms | 3.51 ms | 61.4 ms | 1.7 MiB | 16.9 M | 0.35× |
| `rec_ack/rust` | 7.24 ms | 10.9 ms | 3.26 ms | 73.4 ms | 1.6 MiB | 15.5 M | 0.39× |
| `rec_ack/python` | 36.2 ms | 12.6 ms | 27.3 ms | 84.4 ms | 13.6 MiB | 240.9 M | 1.94× |
| `rec_ack/haskell` | 24.1 ms | 9.97 ms | 17.6 ms | 60.4 ms | 10.9 MiB | 46.6 M | 1.29× |
| `rec_ack/ocaml` | 9.56 ms | 5.92 ms | 6.93 ms | 33.5 ms | 4.7 MiB | 61.1 M | 0.51× |
| `rec_ack/koka` | 10.0 ms | 18.8 ms | 6.70 ms | 140.5 ms | 2.6 MiB | 68.0 M | 0.54× |
| `rec_ack/erlang` | 150.3 ms | 48.4 ms | 116.0 ms | 355.3 ms | 60.0 MiB | 1.46 G | 8.07× |
| `rec_ack/elixir` | 430.5 ms | 113.7 ms | 346.4 ms | 677.7 ms | 67.6 MiB | 2.49 G | 23.13× |
| `rec_ack/go` | 6.09 ms | 1.42 ms | 4.27 ms | 12.0 ms | 4.0 MiB | 21.4 M | 0.33× |

VM / native: 2.97×

Effect overhead (with handlers / direct style): VM 1.85×, native 2.82×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_ack.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_ack/flux` | 55.3 ms | 93.7 ms | 0.590× | 0.000 | faster | 0.4501× |
| `rec_ack/flux-direct` | 29.9 ms | 70.4 ms | 0.425× | 0.000 | faster | 0.3126× |
| `rec_ack/flux-native` | 18.6 ms | 3.23 ms | 5.773× | 0.000 | slower | 1.0660× |
| `rec_ack/flux-native-direct` | 6.60 ms | 1.54 ms | 4.278× | 0.000 | slower | 1.1035× |
| `rec_ack/rust` | 7.24 ms | 1.46 ms | 4.941× | 0.000 | slower | 1.1198× |
| `rec_ack/python` | 36.2 ms | 22.0 ms | 1.645× | 0.000 | slower | 0.6452× |
| `rec_ack/haskell` | 24.1 ms | 16.7 ms | 1.442× | 0.000 | slower | 0.9635× |
| `rec_ack/ocaml` | 9.56 ms | 3.86 ms | 2.477× | 0.000 | slower | 1.0959× |
| `rec_ack/koka` | 10.0 ms | 3.95 ms | 2.535× | 0.000 | slower | 1.0215× |
| `rec_ack/erlang` | 150.3 ms | 74.5 ms | 2.016× | 0.000 | slower | 0.9757× |
| `rec_ack/elixir` | 430.5 ms | 189.8 ms | 2.269× | 0.000 | slower | 0.9946× |
| `rec_ack/go` | 6.09 ms | 3.98 ms | 1.530× | 0.000 | slower | 1.0667× |

Geomean of now / baseline: 1.959×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 33 | 39 | -15.38% |
| `aether_dups` | 1 | 2 | -50.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 11971 | 6137 | +95.06% |
| `compiler_allocs` | 2059222 | 1900854 | +8.33% |
| `core_size` | 262 | 274 | -4.38% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 687908 | 1463697 | -53.00% |
| `vm_instructions` | 2756932 | 3013188 | -8.50% |
<!-- rec-ack-report:end -->

## Recursive Fibonacci with Handlers

Sandmark's `rec_eff_fib`: doubly recursive Fibonacci, with a handler installed around both
recursive calls. The program installs a handler for an effect `E` that nothing performs, as
sandmark's `rec_eff_` programs do, so what it measures is the cost of installing one. The
direct-style twin is sandmark's `rec_seq_` program, the same recursion without handlers.
OCaml's port uses OCaml 5's handlers, as sandmark's does.

Sandmark's `n` is 40. Natively 34 already takes about 3.7 s, so the full size is 31. The
smoke size is 28.

Sources:

- `benchmarks/flux/rec_fib.flx`
- `benchmarks/flux/rec_fib_direct.flx`
- `benchmarks/rust/rec_fib.rs`
- `benchmarks/go/rec_fib/main.go`
- `benchmarks/haskell/rec-fib.hs`
- `benchmarks/ocaml/rec_fib.ml`
- `benchmarks/python/rec_fib.py`
- `benchmarks/erlang/rec_fib.erl`
- `benchmarks/elixir/rec_fib.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench rec_fib
```

Latest report:

<!-- rec-fib-report:start -->
# Recursive Fibonacci with Handlers Benchmark Report

- Generated: 2027-01-02 13:44 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 28 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_fib/flux` | 406.0 ms | 15.5 ms | 395.1 ms | 434.8 ms | 8.7 MiB | 7.16 G | 12.25× |
| `rec_fib/flux-direct` | 99.4 ms | 8.87 ms | 95.2 ms | 141.2 ms | 8.6 MiB | 1.69 G | 3.00× |
| `rec_fib/flux-native` | 33.1 ms | 5.85 ms | 30.5 ms | 58.5 ms | 1.7 MiB | 594.7 M | 1.00× |
| `rec_fib/flux-native-direct` | 5.23 ms | 7.05 ms | 3.41 ms | 43.3 ms | 1.7 MiB | 24.5 M | 0.16× |
| `rec_fib/rust` | 4.79 ms | 5.13 ms | 3.34 ms | 32.8 ms | 1.6 MiB | 23.5 M | 0.14× |
| `rec_fib/python` | 50.6 ms | 12.5 ms | 42.1 ms | 98.7 ms | 13.5 MiB | 620.7 M | 1.53× |
| `rec_fib/haskell` | 19.5 ms | 5.88 ms | 16.4 ms | 50.5 ms | 11.0 MiB | 62.5 M | 0.59× |
| `rec_fib/ocaml` | 16.2 ms | 0.45 ms | 15.5 ms | 17.9 ms | 4.4 MiB | 240.7 M | 0.49× |
| `rec_fib/koka` | 35.8 ms | 2.34 ms | 34.7 ms | 48.9 ms | 2.5 MiB | 589.5 M | 1.08× |
| `rec_fib/erlang` | 131.1 ms | 21.9 ms | 109.0 ms | 189.3 ms | 60.1 MiB | 1.49 G | 3.95× |
| `rec_fib/elixir` | 354.7 ms | 29.3 ms | 334.2 ms | 421.2 ms | 67.4 MiB | 2.46 G | 10.70× |
| `rec_fib/go` | 5.37 ms | 3.99 ms | 4.24 ms | 27.6 ms | 3.9 MiB | 34.5 M | 0.16× |

VM / native: 12.25×

Effect overhead (with handlers / direct style): VM 4.08×, native 6.34×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_fib.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_fib/flux` | 406.0 ms | 395.1 ms | 1.028× | 0.054 | within noise | 0.6633× |
| `rec_fib/flux-direct` | 99.4 ms | 126.7 ms | 0.785× | 0.000 | faster | 0.5642× |
| `rec_fib/flux-native` | 33.1 ms | 21.7 ms | 1.527× | 0.000 | slower | 1.0292× |
| `rec_fib/flux-native-direct` | 5.23 ms | 1.97 ms | 2.647× | 0.000 | slower | 1.0581× |
| `rec_fib/rust` | 4.79 ms | 1.66 ms | 2.891× | 0.000 | slower | 1.0683× |
| `rec_fib/python` | 50.6 ms | 59.0 ms | 0.858× | 0.000 | faster | 0.5013× |
| `rec_fib/haskell` | 19.5 ms | 16.6 ms | 1.172× | 0.000 | slower | 0.9648× |
| `rec_fib/ocaml` | 16.2 ms | 9.62 ms | 1.686× | 0.000 | slower | 1.0963× |
| `rec_fib/koka` | 35.8 ms | 21.0 ms | 1.702× | 0.000 | slower | 0.9766× |
| `rec_fib/erlang` | 131.1 ms | 74.3 ms | 1.765× | 0.000 | slower | 0.9758× |
| `rec_fib/elixir` | 354.7 ms | 131.7 ms | 2.693× | 0.000 | slower | 1.0184× |
| `rec_fib/go` | 5.37 ms | 2.24 ms | 2.394× | 0.000 | slower | 1.0554× |

Geomean of now / baseline: 1.613×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 36 | 42 | -14.29% |
| `aether_dups` | 0 | 1 | -100.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 11971 | 6132 | +95.22% |
| `compiler_allocs` | 2059174 | 1901696 | +8.28% |
| `core_size` | 259 | 271 | -4.43% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 8228624 | 15429815 | -46.67% |
| `vm_instructions` | 17487478 | 20056779 | -12.81% |
<!-- rec-fib-report:end -->

## Recursive Tak

Sandmark's `rec_eff_tak`: `tak(n, 20, 11)`, with a handler installed around each of the
three inner calls. The program installs a handler for an effect `E` that nothing performs, as
sandmark's `rec_eff_` programs do, so what it measures is the cost of installing one. The
direct-style twin is sandmark's `rec_seq_` program, the same recursion without handlers.
OCaml's port uses OCaml 5's handlers, as sandmark's does.

Sandmark's `n` is 40. Natively 32 already takes about 9 s, so the full size is 28. The
smoke size is 25.

Sources:

- `benchmarks/flux/rec_tak.flx`
- `benchmarks/flux/rec_tak_direct.flx`
- `benchmarks/rust/rec_tak.rs`
- `benchmarks/go/rec_tak/main.go`
- `benchmarks/haskell/rec-tak.hs`
- `benchmarks/ocaml/rec_tak.ml`
- `benchmarks/python/rec_tak.py`
- `benchmarks/erlang/rec_tak.erl`
- `benchmarks/elixir/rec_tak.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench rec_tak
```

Latest report:

<!-- rec-tak-report:start -->
# Recursive Tak Benchmark Report

- Generated: 2027-01-02 13:44 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 25 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_tak/flux` | 591.9 ms | 5.44 ms | 584.8 ms | 597.2 ms | 8.8 MiB | 10.89 G | 12.38× |
| `rec_tak/flux-direct` | 144.4 ms | 5.90 ms | 141.9 ms | 167.1 ms | 8.7 MiB | 2.69 G | 3.02× |
| `rec_tak/flux-native` | 47.8 ms | 0.46 ms | 47.2 ms | 49.3 ms | 1.7 MiB | 911.7 M | 1.00× |
| `rec_tak/flux-native-direct` | 6.50 ms | 7.24 ms | 4.34 ms | 50.7 ms | 1.7 MiB | 43.3 M | 0.14× |
| `rec_tak/rust` | 4.66 ms | 0.96 ms | 4.04 ms | 10.3 ms | 1.5 MiB | 43.4 M | 0.10× |
| `rec_tak/python` | 70.0 ms | 7.11 ms | 66.5 ms | 104.2 ms | 13.5 MiB | 962.7 M | 1.46× |
| `rec_tak/haskell` | 18.9 ms | 1.53 ms | 16.1 ms | 24.3 ms | 11.0 MiB | 76.8 M | 0.39× |
| `rec_tak/ocaml` | 25.7 ms | 9.30 ms | 23.0 ms | 87.0 ms | 4.4 MiB | 332.8 M | 0.54× |
| `rec_tak/koka` | 49.5 ms | 1.61 ms | 47.7 ms | 54.6 ms | 2.5 MiB | 871.9 M | 1.04× |
| `rec_tak/erlang` | 128.8 ms | 14.9 ms | 114.0 ms | 168.0 ms | 60.1 MiB | 1.49 G | 2.70× |
| `rec_tak/elixir` | 363.0 ms | 53.8 ms | 331.8 ms | 492.3 ms | 67.5 MiB | 2.46 G | 7.60× |
| `rec_tak/go` | 6.00 ms | 1.97 ms | 5.35 ms | 19.4 ms | 4.0 MiB | 50.4 M | 0.13× |

VM / native: 12.38×

Effect overhead (with handlers / direct style): VM 4.10×, native 7.36×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_tak.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_tak/flux` | 591.9 ms | 549.6 ms | 1.077× | 0.012 | slower | 0.6714× |
| `rec_tak/flux-direct` | 144.4 ms | 210.5 ms | 0.686× | 0.000 | faster | 0.5381× |
| `rec_tak/flux-native` | 47.8 ms | 31.9 ms | 1.496× | 0.000 | slower | 1.0331× |
| `rec_tak/flux-native-direct` | 6.50 ms | 2.37 ms | 2.740× | 0.000 | slower | 1.0362× |
| `rec_tak/rust` | 4.66 ms | 2.24 ms | 2.081× | 0.000 | slower | 1.0369× |
| `rec_tak/python` | 70.0 ms | 89.8 ms | 0.779× | 0.000 | faster | 0.4694× |
| `rec_tak/haskell` | 18.9 ms | 16.2 ms | 1.166× | 0.000 | slower | 0.9733× |
| `rec_tak/ocaml` | 25.7 ms | 13.7 ms | 1.870× | 0.000 | slower | 1.0918× |
| `rec_tak/koka` | 49.5 ms | 28.9 ms | 1.712× | 0.000 | slower | 0.9781× |
| `rec_tak/erlang` | 128.8 ms | 75.4 ms | 1.708× | 0.000 | slower | 0.9688× |
| `rec_tak/elixir` | 363.0 ms | 132.5 ms | 2.741× | 0.000 | slower | 1.0091× |
| `rec_tak/go` | 6.00 ms | 3.02 ms | 1.984× | 0.000 | slower | 1.0341× |

Geomean of now / baseline: 1.534×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 40 | 46 | -13.04% |
| `aether_dups` | 6 | 7 | -14.29% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12033 | 6201 | +94.05% |
| `compiler_allocs` | 2064558 | 1906518 | +8.29% |
| `core_size` | 292 | 304 | -3.95% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 11219200 | 21971997 | -48.94% |
| `vm_instructions` | 29918992 | 31786854 | -5.88% |
<!-- rec-tak-report:end -->

## Recursive Motzkin

Sandmark's `rec_eff_motzkin`: the `n`th Motzkin number by its recurrence, with a handler
installed around each call to `motz` and around the sum. The program installs a handler for an effect `E` that nothing performs, as
sandmark's `rec_eff_` programs do, so what it measures is the cost of installing one. The
direct-style twin is sandmark's `rec_seq_` program, the same recursion without handlers.
OCaml's port uses OCaml 5's handlers, as sandmark's does.

Sandmark's `n` is 21. Natively 20 already takes about 5.8 s, so the full size is 18. The
smoke size is 16.

Sources:

- `benchmarks/flux/rec_motzkin.flx`
- `benchmarks/flux/rec_motzkin_direct.flx`
- `benchmarks/rust/rec_motzkin.rs`
- `benchmarks/go/rec_motzkin/main.go`
- `benchmarks/haskell/rec-motzkin.hs`
- `benchmarks/ocaml/rec_motzkin.ml`
- `benchmarks/python/rec_motzkin.py`
- `benchmarks/erlang/rec_motzkin.erl`
- `benchmarks/elixir/rec_motzkin.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench rec_motzkin
```

Latest report:

<!-- rec-motzkin-report:start -->
# Recursive Motzkin Benchmark Report

- Generated: 2027-01-02 13:45 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 16 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_motzkin/flux` | 478.4 ms | 1.25 ms | 476.7 ms | 480.0 ms | 8.9 MiB | 8.25 G | 14.13× |
| `rec_motzkin/flux-direct` | 186.5 ms | 7.49 ms | 182.3 ms | 208.7 ms | 8.7 MiB | 3.21 G | 5.51× |
| `rec_motzkin/flux-native` | 33.9 ms | 13.8 ms | 30.6 ms | 128.6 ms | 1.7 MiB | 565.4 M | 1.00× |
| `rec_motzkin/flux-native-direct` | 5.60 ms | 5.25 ms | 4.06 ms | 32.6 ms | 1.7 MiB | 31.6 M | 0.17× |
| `rec_motzkin/rust` | 4.88 ms | 4.25 ms | 3.85 ms | 34.2 ms | 1.5 MiB | 30.3 M | 0.14× |
| `rec_motzkin/python` | 92.3 ms | 10.9 ms | 84.0 ms | 128.8 ms | 13.5 MiB | 1.31 G | 2.73× |
| `rec_motzkin/haskell` | 19.4 ms | 1.29 ms | 15.9 ms | 22.0 ms | 11.0 MiB | 88.7 M | 0.57× |
| `rec_motzkin/ocaml` | 17.6 ms | 0.34 ms | 17.0 ms | 18.4 ms | 4.4 MiB | 254.4 M | 0.52× |
| `rec_motzkin/koka` | 45.1 ms | 16.7 ms | 37.7 ms | 129.1 ms | 2.5 MiB | 635.7 M | 1.33× |
| `rec_motzkin/erlang` | 136.0 ms | 28.1 ms | 117.1 ms | 244.9 ms | 60.1 MiB | 1.52 G | 4.02× |
| `rec_motzkin/elixir` | 515.5 ms | 131.9 ms | 404.5 ms | 763.5 ms | 67.4 MiB | 2.55 G | 15.22× |
| `rec_motzkin/go` | 6.40 ms | 2.61 ms | 5.19 ms | 19.1 ms | 4.0 MiB | 49.5 M | 0.19× |

VM / native: 14.13×

Effect overhead (with handlers / direct style): VM 2.57×, native 6.05×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_motzkin.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_motzkin/flux` | 478.4 ms | 463.7 ms | 1.032× | 0.005 | slower | 0.6443× |
| `rec_motzkin/flux-direct` | 186.5 ms | 244.3 ms | 0.763× | 0.000 | faster | 0.4831× |
| `rec_motzkin/flux-native` | 33.9 ms | 18.7 ms | 1.807× | 0.000 | slower | 1.0348× |
| `rec_motzkin/flux-native-direct` | 5.60 ms | 2.07 ms | 2.709× | 0.000 | slower | 1.0497× |
| `rec_motzkin/rust` | 4.88 ms | 1.75 ms | 2.781× | 0.000 | slower | 1.0536× |
| `rec_motzkin/python` | 92.3 ms | 86.5 ms | 1.067× | 0.008 | slower | 0.6466× |
| `rec_motzkin/haskell` | 19.4 ms | 16.0 ms | 1.213× | 0.000 | slower | 0.9796× |
| `rec_motzkin/ocaml` | 17.6 ms | 10.8 ms | 1.631× | 0.000 | slower | 1.0929× |
| `rec_motzkin/koka` | 45.1 ms | 22.7 ms | 1.990× | 0.000 | slower | 0.9757× |
| `rec_motzkin/erlang` | 136.0 ms | 75.5 ms | 1.801× | 0.000 | slower | 0.9811× |
| `rec_motzkin/elixir` | 515.5 ms | 134.8 ms | 3.824× | 0.000 | slower | 1.0414× |
| `rec_motzkin/go` | 6.40 ms | 2.78 ms | 2.302× | 0.000 | slower | 1.0363× |

Geomean of now / baseline: 1.729×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 41 | 48 | -14.58% |
| `aether_dups` | 1 | 2 | -50.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12077 | 6246 | +93.36% |
| `compiler_allocs` | 2074516 | 1917241 | +8.20% |
| `core_size` | 359 | 371 | -3.23% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 8172419 | 17263865 | -52.66% |
| `vm_instructions` | 23866055 | 25367292 | -5.92% |
<!-- rec-motzkin-report:end -->

## Recursive Sudan

Sandmark's `rec_eff_sudan`: Sudan's function `S(2, 2, 2)`, computed `n` times, with a
handler installed around the inner recursive call. The program installs a handler for an effect `E` that nothing performs, as
sandmark's `rec_eff_` programs do, so what it measures is the cost of installing one. The
direct-style twin is sandmark's `rec_seq_` program, the same recursion without handlers.
OCaml's port uses OCaml 5's handlers, as sandmark's does.

Sandmark's `n` is 10,000,000. Natively 2,000,000 already takes about 11 s, so the full
size is 200,000. The smoke size is 30,000.

Sources:

- `benchmarks/flux/rec_sudan.flx`
- `benchmarks/flux/rec_sudan_direct.flx`
- `benchmarks/rust/rec_sudan.rs`
- `benchmarks/go/rec_sudan/main.go`
- `benchmarks/haskell/rec-sudan.hs`
- `benchmarks/ocaml/rec_sudan.ml`
- `benchmarks/python/rec_sudan.py`
- `benchmarks/erlang/rec_sudan.erl`
- `benchmarks/elixir/rec_sudan.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench rec_sudan
```

Latest report:

<!-- rec-sudan-report:start -->
# Recursive Sudan Benchmark Report

- Generated: 2027-01-02 13:46 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 30000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_sudan/flux` | 615.6 ms | 37.3 ms | 576.9 ms | 659.0 ms | 8.7 MiB | 10.47 G | 14.03× |
| `rec_sudan/flux-direct` | 244.4 ms | 26.4 ms | 231.3 ms | 324.6 ms | 8.7 MiB | 4.71 G | 5.57× |
| `rec_sudan/flux-native` | 43.9 ms | 8.46 ms | 39.0 ms | 66.9 ms | 1.7 MiB | 706.1 M | 1.00× |
| `rec_sudan/flux-native-direct` | 4.21 ms | 0.40 ms | 3.69 ms | 5.52 ms | 1.7 MiB | 34.4 M | 0.10× |
| `rec_sudan/rust` | 5.68 ms | 5.76 ms | 3.68 ms | 36.5 ms | 1.6 MiB | 34.1 M | 0.13× |
| `rec_sudan/python` | 95.5 ms | 9.32 ms | 89.2 ms | 127.7 ms | 13.5 MiB | 1.58 G | 2.18× |
| `rec_sudan/haskell` | 18.7 ms | 1.33 ms | 16.2 ms | 23.6 ms | 10.9 MiB | 74.2 M | 0.43× |
| `rec_sudan/ocaml` | 25.5 ms | 5.82 ms | 23.0 ms | 54.9 ms | 4.4 MiB | 258.9 M | 0.58× |
| `rec_sudan/koka` | 44.9 ms | 0.65 ms | 43.9 ms | 46.9 ms | 2.5 MiB | 629.8 M | 1.02× |
| `rec_sudan/erlang` | 133.5 ms | 6.95 ms | 121.5 ms | 148.3 ms | 60.0 MiB | 1.53 G | 3.04× |
| `rec_sudan/elixir` | 376.1 ms | 12.2 ms | 358.3 ms | 391.9 ms | 67.3 MiB | 2.57 G | 8.57× |
| `rec_sudan/go` | 8.68 ms | 8.33 ms | 5.42 ms | 43.5 ms | 4.0 MiB | 53.2 M | 0.20× |

VM / native: 14.03×

Effect overhead (with handlers / direct style): VM 2.52×, native 10.43×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_sudan.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_sudan/flux` | 615.6 ms | 541.4 ms | 1.137× | 0.012 | slower | 0.6299× |
| `rec_sudan/flux-direct` | 244.4 ms | 296.6 ms | 0.824× | 0.001 | faster | 0.5588× |
| `rec_sudan/flux-native` | 43.9 ms | 22.5 ms | 1.948× | 0.000 | slower | 1.0681× |
| `rec_sudan/flux-native-direct` | 4.21 ms | 1.18 ms | 3.554× | 0.000 | slower | 2.4761× |
| `rec_sudan/rust` | 5.68 ms | 1.72 ms | 3.312× | 0.000 | slower | 1.0487× |
| `rec_sudan/python` | 95.5 ms | 119.3 ms | 0.801× | 0.000 | faster | 0.5065× |
| `rec_sudan/haskell` | 18.7 ms | 16.6 ms | 1.133× | 0.000 | slower | 0.9749× |
| `rec_sudan/ocaml` | 25.5 ms | 17.3 ms | 1.470× | 0.000 | slower | 1.0906× |
| `rec_sudan/koka` | 44.9 ms | 30.4 ms | 1.475× | 0.000 | slower | 0.9774× |
| `rec_sudan/erlang` | 133.5 ms | 76.1 ms | 1.755× | 0.000 | slower | 0.9827× |
| `rec_sudan/elixir` | 376.1 ms | 134.8 ms | 2.789× | 0.000 | slower | 1.0463× |
| `rec_sudan/go` | 8.68 ms | 3.13 ms | 2.776× | 0.000 | slower | 1.0351× |

Geomean of now / baseline: 1.698×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 35 | 41 | -14.63% |
| `aether_dups` | 2 | 3 | -33.33% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12007 | 6174 | +94.48% |
| `compiler_allocs` | 2064110 | 1905623 | +8.32% |
| `core_size` | 301 | 313 | -3.83% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 8160980 | 17462981 | -53.27% |
| `vm_instructions` | 34293729 | 40531887 | -15.39% |
<!-- rec-sudan-report:end -->

## Recursive Even/Odd

Sandmark's `rec_eff_evenodd`: `even(n)` and `odd(n)` by mutual recursion, with a handler
installed around each call to `odd`, so the handlers nest `n / 2` deep. The program installs a handler for an effect `E` that nothing performs, as
sandmark's `rec_eff_` programs do, so what it measures is the cost of installing one. The
direct-style twin is sandmark's `rec_seq_` program, the same recursion without handlers.
OCaml's port uses OCaml 5's handlers, as sandmark's does.
The Rust, Go and Python ports walk the recursion as a loop, since those languages don't
promise tail calls.

Each install copies the evidence vector, so its cost grows with the depth and the run with
its square. Natively 10,000 takes about 0.4 s, 20,000 about 1.5 s, and 100,000 more than
20 s, so the full size is 20,000, far below sandmark's 500,000,000. The smoke size is
10,000.

Sources:

- `benchmarks/flux/rec_evenodd.flx`
- `benchmarks/flux/rec_evenodd_direct.flx`
- `benchmarks/rust/rec_evenodd.rs`
- `benchmarks/go/rec_evenodd/main.go`
- `benchmarks/haskell/rec-evenodd.hs`
- `benchmarks/ocaml/rec_evenodd.ml`
- `benchmarks/python/rec_evenodd.py`
- `benchmarks/erlang/rec_evenodd.erl`
- `benchmarks/elixir/rec_evenodd.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench rec_evenodd
```

Latest report:

<!-- rec-evenodd-report:start -->
# Recursive Even/Odd Benchmark Report

- Generated: 2027-01-02 13:46 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 10000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_evenodd/flux` | 20.5 ms | 15.3 ms | 14.7 ms | 121.0 ms | 10.5 MiB | 180.2 M | 4.90× |
| `rec_evenodd/flux-direct` | 15.3 ms | 4.01 ms | 11.4 ms | 30.4 ms | 8.7 MiB | 119.5 M | 3.67× |
| `rec_evenodd/flux-native` | 4.19 ms | 0.97 ms | 3.50 ms | 8.72 ms | 2.5 MiB | 21.5 M | 1.00× |
| `rec_evenodd/flux-native-direct` | 3.83 ms | 1.01 ms | 3.05 ms | 8.16 ms | 1.7 MiB | 15.5 M | 0.92× |
| `rec_evenodd/rust` | 3.92 ms | 1.37 ms | 2.94 ms | 9.40 ms | 1.5 MiB | 14.2 M | 0.94× |
| `rec_evenodd/python` | 24.8 ms | 10.2 ms | 22.0 ms | 94.8 ms | 13.5 MiB | 146.0 M | 5.92× |
| `rec_evenodd/haskell` | 20.9 ms | 4.91 ms | 17.4 ms | 46.1 ms | 11.0 MiB | 44.6 M | 5.00× |
| `rec_evenodd/ocaml` | 5.72 ms | 3.14 ms | 4.46 ms | 27.1 ms | 5.7 MiB | 28.3 M | 1.37× |
| `rec_evenodd/koka` | 4.93 ms | 2.06 ms | 3.84 ms | 18.9 ms | 4.0 MiB | 24.0 M | 1.18× |
| `rec_evenodd/erlang` | 136.1 ms | 14.7 ms | 121.2 ms | 177.0 ms | 60.4 MiB | 1.54 G | 32.51× |
| `rec_evenodd/elixir` | 357.2 ms | 10.1 ms | 342.9 ms | 370.3 ms | 67.3 MiB | 2.48 G | 85.32× |
| `rec_evenodd/go` | 4.83 ms | 3.56 ms | 3.26 ms | 24.0 ms | 4.0 MiB | 18.2 M | 1.15× |

VM / native: 4.90×

Effect overhead (with handlers / direct style): VM 1.34×, native 1.09×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_evenodd.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_evenodd/flux` | 20.5 ms | 57.7 ms | 0.356× | 0.000 | faster | 0.1969× |
| `rec_evenodd/flux-direct` | 15.3 ms | 54.9 ms | 0.279× | 0.000 | faster | 0.1409× |
| `rec_evenodd/flux-native` | 4.19 ms | 2.06 ms | 2.033× | 0.000 | slower | 1.0813× |
| `rec_evenodd/flux-native-direct` | 3.83 ms | 1.29 ms | 2.970× | 0.000 | slower | 1.1121× |
| `rec_evenodd/rust` | 3.92 ms | 1.19 ms | 3.290× | 0.000 | slower | 1.1281× |
| `rec_evenodd/python` | 24.8 ms | 15.2 ms | 1.634× | 0.000 | slower | 0.8346× |
| `rec_evenodd/haskell` | 20.9 ms | 17.2 ms | 1.214× | 0.000 | slower | 0.9590× |
| `rec_evenodd/ocaml` | 5.72 ms | 2.17 ms | 2.641× | 0.000 | slower | 1.1243× |
| `rec_evenodd/koka` | 4.93 ms | 1.74 ms | 2.824× | 0.000 | slower | 1.1191× |
| `rec_evenodd/erlang` | 136.1 ms | 79.4 ms | 1.715× | 0.000 | slower | 0.9827× |
| `rec_evenodd/elixir` | 357.2 ms | 140.2 ms | 2.547× | 0.000 | slower | 1.0362× |
| `rec_evenodd/go` | 4.83 ms | 1.51 ms | 3.192× | 0.000 | slower | 1.1045× |

Geomean of now / baseline: 1.650×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 33 | 39 | -15.38% |
| `aether_dups` | 1 | 2 | -50.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 11986 | 6132 | +95.47% |
| `compiler_allocs` | 2060387 | 1903102 | +8.26% |
| `core_size` | 251 | 263 | -4.56% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 81003 | 153006 | -47.06% |
| `vm_instructions` | 243748 | 241902 | +0.76% |
<!-- rec-evenodd-report:end -->

## Channel Ping-Pong

Two fibers on one worker pass a number back and forth over two rendezvous channels, n
round trips: the pinger sends 1 to n, the ponger answers each with one more. It prints
how many the ponger answered and the sum of the answers. Each round trip is two channel
handoffs and two fiber switches.

Sources:

- `benchmarks/flux/ping_pong.flx`
- `benchmarks/rust/ping_pong.rs`
- `benchmarks/go/ping_pong/main.go`
- `benchmarks/haskell/ping-pong.hs`
- `benchmarks/ocaml/ping_pong.ml`
- `benchmarks/python/ping_pong.py`
- `benchmarks/erlang/ping_pong.erl`
- `benchmarks/elixir/ping_pong.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench ping_pong
```

Latest report:

<!-- ping-pong-report:start -->
# Channel Ping-Pong Benchmark Report

- Generated: 2027-01-02 13:48 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 300000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `ping_pong/flux` | 1.521 s | 21.2 ms | 1.507 s | 1.545 s | 9.7 MiB | 19.96 G | 1.92× |
| `ping_pong/flux-native` | 793.9 ms | 5.69 ms | 789.8 ms | 800.4 ms | 18.6 MiB | 10.62 G | 1.00× |
| `ping_pong/rust` | 1.118 s | 60.0 ms | 1.052 s | 1.169 s | 1.6 MiB | 7.79 G | 1.41× |
| `ping_pong/python` | 8.774 s | 336.9 ms | 8.459 s | 9.129 s | 23.7 MiB | 24.66 G | 11.05× |
| `ping_pong/haskell` | 44.5 ms | 3.91 ms | 31.9 ms | 58.7 ms | 11.0 MiB | 451.6 M | 0.06× |
| `ping_pong/ocaml` | 55.9 ms | 7.19 ms | 52.6 ms | 97.0 ms | 4.7 MiB | 563.3 M | 0.07× |
| `ping_pong/erlang` | 635.0 ms | 32.3 ms | 607.3 ms | 681.6 ms | 51.5 MiB | 3.10 G | 0.80× |
| `ping_pong/elixir` | 855.6 ms | 18.0 ms | 839.7 ms | 875.1 ms | 59.0 MiB | 3.79 G | 1.08× |
| `ping_pong/go` | 66.0 ms | 2.09 ms | 63.4 ms | 77.0 ms | 4.2 MiB | 896.3 M | 0.08× |

VM / native: 1.92×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/ping_pong.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `ping_pong/flux` | 1.521 s | 1.231 s | 1.235× | 0.081 | within noise | 0.6596× |
| `ping_pong/flux-native` | 793.9 ms | 517.2 ms | 1.535× | 0.037 | slower | 1.0018× |
| `ping_pong/rust` | 1.118 s | 879.5 ms | 1.271× | 0.081 | within noise | 0.9333× |
| `ping_pong/python` | 8.774 s | 8.941 s | 0.981× | 0.663 | within noise | 0.5640× |
| `ping_pong/haskell` | 44.5 ms | 27.9 ms | 1.594× | 0.000 | slower | 0.9970× |
| `ping_pong/ocaml` | 55.9 ms | 36.0 ms | 1.553× | 0.000 | slower | 1.0285× |
| `ping_pong/erlang` | 635.0 ms | 534.1 ms | 1.189× | 0.020 | slower | 1.0258× |
| `ping_pong/elixir` | 855.6 ms | 581.6 ms | 1.471× | 0.037 | slower | 1.0638× |
| `ping_pong/go` | 66.0 ms | 39.4 ms | 1.676× | 0.000 | slower | 1.0025× |

Geomean of now / baseline: 1.371×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 44 | 54 | -18.52% |
| `aether_dups` | 5 | 6 | -16.67% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 12718 | 6890 | +84.59% |
| `compiler_allocs` | 2260571 | 2188224 | +3.31% |
| `core_size` | 357 | 369 | -3.25% |
| `core_unsolved_types` | 2 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 9601192 | 34203492 | -71.93% |
| `vm_instructions` | 28504043 | 29402223 | -3.05% |
<!-- ping-pong-report:end -->

## Chameneos

The Benchmarks Game's chameneos-redux, on channels: creature fibers ask a mall fiber for
a meeting, the mall pairs two requests, and both creatures take the complement of their
two colours. After n meetings the mall turns every request away. It runs a game of 3
creatures and one of 10, as the original does, and prints the complement table and each
game's total of meetings, 2n. The original also prints each creature's count and how
often it met itself; those depend on the order the fibers run in, so they aren't printed.

Sources:

- `benchmarks/flux/chameneos.flx`
- `benchmarks/rust/chameneos.rs`
- `benchmarks/go/chameneos/main.go`
- `benchmarks/haskell/chameneos.hs`
- `benchmarks/ocaml/chameneos.ml`
- `benchmarks/python/chameneos.py`
- `benchmarks/erlang/chameneos.erl`
- `benchmarks/elixir/chameneos.ex`

Run the cross-language benchmark:

```bash
cargo xtask bench chameneos
```

Latest report:

<!-- chameneos-report:start -->
# Chameneos Benchmark Report

- Generated: 2027-01-02 13:49 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux 0d1368b3; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.15.3; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `chameneos/flux` | 1.136 s | 46.1 ms | 1.107 s | 1.189 s | 10.1 MiB | 15.84 G | 2.10× |
| `chameneos/flux-native` | 541.3 ms | 11.4 ms | 530.9 ms | 555.4 ms | 18.7 MiB | 6.97 G | 1.00× |
| `chameneos/rust` | 1.121 s | 13.1 ms | 1.109 s | 1.135 s | 1.9 MiB | 7.31 G | 2.07× |
| `chameneos/python` | 6.035 s | 152.4 ms | 5.901 s | 6.201 s | 23.7 MiB | 19.61 G | 11.15× |
| `chameneos/haskell` | 26.9 ms | 9.21 ms | 18.1 ms | 52.4 ms | 10.9 MiB | 250.5 M | 0.05× |
| `chameneos/ocaml` | 29.4 ms | 1.23 ms | 28.5 ms | 37.3 ms | 4.6 MiB | 287.6 M | 0.05× |
| `chameneos/erlang` | 356.8 ms | 11.6 ms | 340.4 ms | 372.9 ms | 51.3 MiB | 2.10 G | 0.66× |
| `chameneos/elixir` | 565.6 ms | 14.9 ms | 553.6 ms | 583.9 ms | 58.6 MiB | 2.80 G | 1.04× |
| `chameneos/go` | 50.1 ms | 7.55 ms | 45.4 ms | 94.4 ms | 4.2 MiB | 611.8 M | 0.09× |

VM / native: 2.10×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/chameneos.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `chameneos/flux` | 1.136 s | 989.1 ms | 1.148× | 0.081 | within noise | 0.6199× |
| `chameneos/flux-native` | 541.3 ms | 355.4 ms | 1.523× | 0.004 | slower | 0.9996× |
| `chameneos/rust` | 1.121 s | 793.4 ms | 1.413× | 0.081 | within noise | 0.9840× |
| `chameneos/python` | 6.035 s | 6.420 s | 0.940× | 0.081 | within noise | 0.5624× |
| `chameneos/haskell` | 26.9 ms | 15.4 ms | 1.748× | 0.000 | slower | 0.9963× |
| `chameneos/ocaml` | 29.4 ms | 19.0 ms | 1.548× | 0.000 | slower | 1.0294× |
| `chameneos/erlang` | 356.8 ms | 280.0 ms | 1.274× | 0.000 | slower | 1.0256× |
| `chameneos/elixir` | 565.6 ms | 332.5 ms | 1.701× | 0.003 | slower | 1.0801× |
| `chameneos/go` | 50.1 ms | 27.9 ms | 1.795× | 0.000 | slower | 1.0039× |

Geomean of now / baseline: 1.426×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 76 | 91 | -16.48% |
| `aether_dups` | 12 | 13 | -7.69% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 13462 | 7630 | +76.44% |
| `compiler_allocs` | 2361882 | 2286864 | +3.28% |
| `core_size` | 871 | 883 | -1.36% |
| `core_unsolved_types` | 3 | – | – |
| `core_untyped_binders` | 0 | – | – |
| `vm_allocs` | 5802211 | 28408026 | -79.58% |
| `vm_instructions` | 30908758 | 30507267 | +1.32% |
<!-- chameneos-report:end -->
