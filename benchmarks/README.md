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

- Generated: 2026-12-18 17:41 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 12 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `binarytrees/flux` | 312.8 ms | 3.42 ms | 307.3 ms | 318.7 ms | 19.7 MiB | 9.17 G | 93.34× |
| `binarytrees/flux-native` | 3.35 ms | 0.11 ms | 3.13 ms | 3.76 ms | 2.2 MiB | 64.1 M | 1.00× |
| `binarytrees/rust` | 13.1 ms | 1.20 ms | 12.2 ms | 18.6 ms | 2.4 MiB | 393.5 M | 3.90× |
| `binarytrees/python` | 95.1 ms | 2.08 ms | 92.4 ms | 104.8 ms | 11.7 MiB | 2.37 G | 28.38× |
| `binarytrees/haskell` | 16.4 ms | 0.48 ms | 14.6 ms | 17.5 ms | 11.4 MiB | 83.0 M | 4.88× |
| `binarytrees/ocaml` | 5.28 ms | 0.36 ms | 4.69 ms | 6.01 ms | 3.4 MiB | 34.3 M | 1.58× |
| `binarytrees/erlang` | 75.9 ms | 2.72 ms | 73.9 ms | 91.3 ms | 61.3 MiB | 1.57 G | 22.66× |
| `binarytrees/elixir` | 140.8 ms | 7.84 ms | 132.4 ms | 159.4 ms | 68.1 MiB | 2.47 G | 42.02× |
| `binarytrees/go` | 7.87 ms | 0.29 ms | 7.35 ms | 8.70 ms | 9.9 MiB | 160.5 M | 2.35× |

VM / native: 93.34×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/binarytrees.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `binarytrees/flux` | 312.8 ms | 454.2 ms | 0.689× | 0.002 | faster | 0.7504× |
| `binarytrees/flux-native` | 3.35 ms | 3.38 ms | 0.991× | 0.056 | within noise | 0.9659× |
| `binarytrees/rust` | 13.1 ms | 17.9 ms | 0.729× | 0.000 | faster | 0.7407× |
| `binarytrees/python` | 95.1 ms | 95.7 ms | 0.994× | 0.004 | faster | 0.9990× |
| `binarytrees/erlang` | 75.9 ms | 76.6 ms | 0.991× | 0.000 | faster | 0.9747× |
| `binarytrees/elixir` | 140.8 ms | 135.2 ms | 1.041× | 0.076 | within noise | 0.9795× |
| `binarytrees/go` | 7.87 ms | 7.25 ms | 1.085× | 0.000 | slower | 0.9972× |

Geomean of now / baseline: 0.919×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 50 | 50 | +0.00% |
| `aether_dups` | 5 | 6 | -16.67% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6393 | 6398 | -0.08% |
| `compiler_allocs` | 1951226 | 2032267 | -3.99% |
| `core_size` | 510 | 510 | +0.00% |
| `vm_allocs` | 10860613 | 12237161 | -11.25% |
| `vm_instructions` | 19666202 | 22720475 | -13.44% |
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

- Generated: 2026-12-18 17:42 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 16 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `cfold/flux` | 343.4 ms | 4.82 ms | 338.6 ms | 354.4 ms | 64.7 MiB | 10.24 G | 57.54× |
| `cfold/flux-native` | 5.97 ms | 0.13 ms | 5.75 ms | 6.28 ms | 11.4 MiB | 84.9 M | 1.00× |
| `cfold/rust` | 15.7 ms | 0.63 ms | 14.8 ms | 18.3 ms | 35.0 MiB | 346.4 M | 2.63× |
| `cfold/python` | 158.3 ms | 2.99 ms | 152.7 ms | 165.5 ms | 97.0 MiB | 3.50 G | 26.53× |
| `cfold/haskell` | 16.3 ms | 0.59 ms | 14.2 ms | 17.8 ms | 19.3 MiB | 246.3 M | 2.74× |
| `cfold/ocaml` | 8.92 ms | 0.26 ms | 8.54 ms | 9.68 ms | 16.2 MiB | 164.7 M | 1.49× |
| `cfold/erlang` | 90.0 ms | 9.54 ms | 84.3 ms | 129.1 ms | 106.5 MiB | 1.76 G | 15.08× |
| `cfold/elixir` | 143.0 ms | 1.33 ms | 140.7 ms | 145.6 ms | 111.9 MiB | 2.66 G | 23.97× |
| `cfold/go` | 15.4 ms | 0.51 ms | 14.5 ms | 16.8 ms | 31.3 MiB | 521.1 M | 2.57× |

VM / native: 57.54×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/cfold.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `cfold/flux` | 343.4 ms | 532.3 ms | 0.645× | 0.004 | faster | 0.7166× |
| `cfold/flux-native` | 5.97 ms | 6.54 ms | 0.913× | 0.000 | faster | 0.9353× |
| `cfold/rust` | 15.7 ms | 19.0 ms | 0.825× | 0.000 | faster | 0.7928× |
| `cfold/python` | 158.3 ms | 162.3 ms | 0.975× | 0.000 | faster | 0.9986× |
| `cfold/erlang` | 90.0 ms | 88.1 ms | 1.022× | 0.014 | slower | 0.9836× |
| `cfold/elixir` | 143.0 ms | 148.6 ms | 0.963× | 0.000 | faster | 0.9867× |
| `cfold/go` | 15.4 ms | 15.7 ms | 0.975× | 0.000 | faster | 1.0036× |

Geomean of now / baseline: 0.893×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 72 | 72 | +0.00% |
| `aether_dups` | 27 | 28 | -3.57% |
| `aether_reuses` | 10 | 10 | +0.00% |
| `bytecode_bytes` | 6994 | 6985 | +0.13% |
| `compiler_allocs` | 1972710 | 2055643 | -4.03% |
| `core_size` | 584 | 584 | +0.00% |
| `vm_allocs` | 14478427 | 17968490 | -19.42% |
| `vm_instructions` | 18921444 | 21058862 | -10.15% |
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

- Generated: 2026-12-18 17:42 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 8 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `deriv/flux` | 652.4 ms | 1.94 ms | 650.2 ms | 654.8 ms | 49.7 MiB | 18.26 G | 83.39× |
| `deriv/flux-native` | 7.82 ms | 0.19 ms | 7.41 ms | 8.27 ms | 12.4 MiB | 177.8 M | 1.00× |
| `deriv/rust` | 19.0 ms | 0.74 ms | 17.9 ms | 20.7 ms | 29.6 MiB | 475.2 M | 2.42× |
| `deriv/python` | 247.7 ms | 3.78 ms | 243.6 ms | 257.1 ms | 35.0 MiB | 5.69 G | 31.65× |
| `deriv/haskell` | 28.4 ms | 0.73 ms | 26.5 ms | 29.1 ms | 26.3 MiB | 375.6 M | 3.63× |
| `deriv/ocaml` | 10.4 ms | 0.16 ms | 10.1 ms | 10.8 ms | 11.8 MiB | 218.9 M | 1.33× |
| `deriv/erlang` | 86.8 ms | 1.02 ms | 84.5 ms | 89.6 ms | 108.7 MiB | 1.79 G | 11.09× |
| `deriv/elixir` | 144.8 ms | 1.12 ms | 143.1 ms | 147.3 ms | 114.1 MiB | 2.69 G | 18.51× |
| `deriv/go` | 15.1 ms | 0.30 ms | 14.6 ms | 16.1 ms | 23.0 MiB | 578.3 M | 1.93× |

VM / native: 83.39×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/deriv.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `deriv/flux` | 652.4 ms | 1.202 s | 0.543× | 0.052 | within noise | 0.5892× |
| `deriv/flux-native` | 7.82 ms | 8.41 ms | 0.930× | 0.000 | faster | 1.0187× |
| `deriv/rust` | 19.0 ms | 24.3 ms | 0.782× | 0.000 | faster | 0.8286× |
| `deriv/python` | 247.7 ms | 271.6 ms | 0.912× | 0.000 | faster | 0.9984× |
| `deriv/erlang` | 86.8 ms | 99.1 ms | 0.876× | 0.000 | faster | 0.9703× |
| `deriv/elixir` | 144.8 ms | 167.6 ms | 0.864× | 0.000 | faster | 0.9703× |
| `deriv/go` | 15.1 ms | 16.0 ms | 0.944× | 0.000 | faster | 0.9977× |

Geomean of now / baseline: 0.824×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 79 | 79 | +0.00% |
| `aether_dups` | 39 | 39 | +0.00% |
| `aether_reuses` | 18 | 18 | +0.00% |
| `bytecode_bytes` | 7733 | 7904 | -2.16% |
| `compiler_allocs` | 2022997 | 2112369 | -4.23% |
| `core_size` | 922 | 922 | +0.00% |
| `vm_allocs` | 27176199 | 40518041 | -32.93% |
| `vm_instructions` | 33582436 | 49171565 | -31.70% |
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

- Generated: 2026-12-18 17:42 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 11 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `nqueens/flux` | 1.952 s | 2.95 ms | 1.949 s | 1.955 s | 18.4 MiB | 62.54 G | 149.88× |
| `nqueens/flux-native` | 13.0 ms | 0.14 ms | 12.7 ms | 13.4 ms | 1.9 MiB | 164.3 M | 1.00× |
| `nqueens/rust` | 12.3 ms | 0.25 ms | 12.0 ms | 13.1 ms | 1.9 MiB | 145.9 M | 0.95× |
| `nqueens/python` | 509.7 ms | 6.13 ms | 502.8 ms | 518.5 ms | 10.7 MiB | 14.59 G | 39.15× |
| `nqueens/haskell` | 28.3 ms | 0.54 ms | 26.3 ms | 28.8 ms | 11.3 MiB | 256.3 M | 2.17× |
| `nqueens/ocaml` | 14.0 ms | 0.14 ms | 13.8 ms | 14.5 ms | 4.7 MiB | 173.9 M | 1.08× |
| `nqueens/erlang` | 87.9 ms | 0.92 ms | 85.9 ms | 90.0 ms | 60.6 MiB | 1.78 G | 6.75× |
| `nqueens/elixir` | 145.2 ms | 1.04 ms | 142.8 ms | 147.8 ms | 67.1 MiB | 2.68 G | 11.15× |
| `nqueens/go` | 12.4 ms | 0.19 ms | 12.1 ms | 12.8 ms | 4.3 MiB | 120.1 M | 0.96× |

VM / native: 149.88×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/nqueens.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `nqueens/flux` | 1.952 s | 2.606 s | 0.749× | 0.081 | within noise | 0.8702× |
| `nqueens/flux-native` | 13.0 ms | 14.3 ms | 0.911× | 0.000 | faster | 0.8861× |
| `nqueens/rust` | 12.3 ms | 13.8 ms | 0.891× | 0.000 | faster | 0.8832× |
| `nqueens/python` | 509.7 ms | 543.2 ms | 0.938× | 0.012 | faster | 0.9996× |
| `nqueens/erlang` | 87.9 ms | 94.0 ms | 0.935× | 0.000 | faster | 0.9788× |
| `nqueens/elixir` | 145.2 ms | 155.4 ms | 0.934× | 0.000 | faster | 0.9865× |
| `nqueens/go` | 12.4 ms | 13.1 ms | 0.950× | 0.000 | faster | 0.9912× |

Geomean of now / baseline: 0.899×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 41 | 43 | -4.65% |
| `aether_dups` | 5 | 6 | -16.67% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6251 | 6245 | +0.10% |
| `compiler_allocs` | 1915684 | 1997370 | -4.09% |
| `core_size` | 376 | 376 | +0.00% |
| `vm_allocs` | 58838774 | 50257371 | +17.07% |
| `vm_instructions` | 160535230 | 188827722 | -14.98% |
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

- Generated: 2026-12-18 17:43 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 48 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `qsort/flux` | 320.9 ms | 1.86 ms | 318.3 ms | 323.8 ms | 18.7 MiB | 9.18 G | 71.37× |
| `qsort/flux-native` | 4.50 ms | 0.12 ms | 4.28 ms | 4.87 ms | 2.0 MiB | 95.7 M | 1.00× |
| `qsort/rust` | 1.37 ms | 0.05 ms | 1.30 ms | 1.50 ms | 2.0 MiB | 18.0 M | 0.30× |
| `qsort/python` | 36.8 ms | 0.51 ms | 35.6 ms | 38.3 ms | 10.9 MiB | 777.7 M | 8.19× |
| `qsort/haskell` | 16.4 ms | 0.31 ms | 14.4 ms | 16.7 ms | 11.3 MiB | 84.4 M | 3.64× |
| `qsort/ocaml` | 3.57 ms | 0.24 ms | 3.32 ms | 4.39 ms | 3.0 MiB | 71.3 M | 0.79× |
| `qsort/erlang` | 73.4 ms | 0.95 ms | 71.9 ms | 75.3 ms | 60.5 MiB | 1.52 G | 16.33× |
| `qsort/elixir` | 131.0 ms | 0.77 ms | 129.2 ms | 132.7 ms | 67.5 MiB | 2.42 G | 29.14× |
| `qsort/go` | 7.56 ms | 0.25 ms | 7.02 ms | 8.20 ms | 10.7 MiB | 133.6 M | 1.68× |

VM / native: 71.37×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/qsort.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `qsort/flux` | 320.9 ms | 771.4 ms | 0.416× | 0.016 | faster | 0.4445× |
| `qsort/flux-native` | 4.50 ms | 23.2 ms | 0.194× | 0.000 | faster | 0.1762× |
| `qsort/rust` | 1.37 ms | 1.55 ms | 0.882× | 0.000 | faster | 0.9515× |
| `qsort/python` | 36.8 ms | 40.2 ms | 0.916× | 0.000 | faster | 0.9961× |
| `qsort/erlang` | 73.4 ms | 80.0 ms | 0.918× | 0.000 | faster | 0.9743× |
| `qsort/elixir` | 131.0 ms | 140.2 ms | 0.935× | 0.000 | faster | 0.9840× |
| `qsort/go` | 7.56 ms | 7.82 ms | 0.966× | 0.001 | faster | 0.9876× |

Geomean of now / baseline: 0.659×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 62 | 66 | -6.06% |
| `aether_dups` | 4 | 6 | -33.33% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6839 | 6871 | -0.47% |
| `compiler_allocs` | 1982991 | 2054042 | -3.46% |
| `core_size` | 824 | 727 | +13.34% |
| `vm_allocs` | 10258289 | 24707096 | -58.48% |
| `vm_instructions` | 18647648 | 32980006 | -43.46% |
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

- Generated: 2026-12-18 17:44 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree_ck/flux` | 1.389 s | 13.8 ms | 1.374 s | 1.402 s | 26.6 MiB | 38.21 G | 207.50× |
| `rbtree_ck/flux-native` | 6.70 ms | 0.12 ms | 6.47 ms | 6.97 ms | 4.6 MiB | 178.2 M | 1.00× |
| `rbtree_ck/rust` | 21.2 ms | 1.11 ms | 19.7 ms | 25.4 ms | 8.8 MiB | 599.0 M | 3.16× |
| `rbtree_ck/python` | 224.4 ms | 1.41 ms | 222.1 ms | 226.4 ms | 16.5 MiB | 5.79 G | 33.52× |
| `rbtree_ck/haskell` | 15.7 ms | 0.79 ms | 13.7 ms | 16.5 ms | 16.2 MiB | 198.8 M | 2.35× |
| `rbtree_ck/ocaml` | 5.78 ms | 0.13 ms | 5.61 ms | 6.10 ms | 7.0 MiB | 109.3 M | 0.86× |
| `rbtree_ck/erlang` | 78.9 ms | 1.37 ms | 77.0 ms | 84.7 ms | 69.7 MiB | 1.64 G | 11.79× |
| `rbtree_ck/elixir` | 135.6 ms | 0.91 ms | 133.6 ms | 136.9 ms | 76.0 MiB | 2.52 G | 20.25× |
| `rbtree_ck/go` | 22.4 ms | 0.29 ms | 21.9 ms | 23.0 ms | 11.8 MiB | 667.8 M | 3.34× |

VM / native: 207.50×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rbtree_ck.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rbtree_ck/flux` | 1.389 s | 2.412 s | 0.576× | 0.081 | within noise | 0.5999× |
| `rbtree_ck/flux-native` | 6.70 ms | 13.4 ms | 0.501× | 0.000 | faster | 0.5061× |
| `rbtree_ck/rust` | 21.2 ms | 30.1 ms | 0.703× | 0.000 | faster | 0.7109× |
| `rbtree_ck/python` | 224.4 ms | 235.8 ms | 0.952× | 0.000 | faster | 0.9996× |
| `rbtree_ck/erlang` | 78.9 ms | 83.9 ms | 0.941× | 0.000 | faster | 0.9838× |
| `rbtree_ck/elixir` | 135.6 ms | 144.1 ms | 0.941× | 0.000 | faster | 0.9820× |
| `rbtree_ck/go` | 22.4 ms | 23.3 ms | 0.959× | 0.000 | faster | 0.9888× |

Geomean of now / baseline: 0.772×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 65 | 64 | +1.56% |
| `aether_dups` | 44 | 45 | -2.22% |
| `aether_reuses` | 19 | 17 | +11.76% |
| `bytecode_bytes` | 7782 | 7831 | -0.63% |
| `compiler_allocs` | 1996428 | 2079740 | -4.01% |
| `core_size` | 645 | 645 | +0.00% |
| `vm_allocs` | 55638540 | 81997993 | -32.15% |
| `vm_instructions` | 74142720 | 104410666 | -28.99% |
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

- Generated: 2026-12-18 17:45 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree/flux` | 1.384 s | 1.01 ms | 1.383 s | 1.385 s | 26.6 MiB | 38.26 G | 206.82× |
| `rbtree/flux-native` | 6.69 ms | 0.13 ms | 6.46 ms | 6.97 ms | 4.6 MiB | 178.2 M | 1.00× |
| `rbtree/rust` | 21.3 ms | 0.90 ms | 20.0 ms | 24.8 ms | 8.8 MiB | 616.4 M | 3.19× |
| `rbtree/python` | 216.7 ms | 1.37 ms | 213.9 ms | 218.7 ms | 16.5 MiB | 5.57 G | 32.39× |
| `rbtree/haskell` | 15.9 ms | 0.54 ms | 13.5 ms | 16.4 ms | 16.3 MiB | 200.5 M | 2.37× |
| `rbtree/ocaml` | 5.71 ms | 0.13 ms | 5.52 ms | 6.10 ms | 7.0 MiB | 108.9 M | 0.85× |
| `rbtree/erlang` | 79.1 ms | 1.21 ms | 77.2 ms | 81.6 ms | 69.8 MiB | 1.64 G | 11.82× |
| `rbtree/elixir` | 135.7 ms | 1.07 ms | 133.3 ms | 137.6 ms | 76.0 MiB | 2.52 G | 20.29× |
| `rbtree/go` | 22.3 ms | 0.38 ms | 21.7 ms | 23.1 ms | 11.8 MiB | 664.8 M | 3.34× |

VM / native: 206.82×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rbtree.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rbtree/flux` | 1.384 s | 2.352 s | 0.588× | 0.081 | within noise | 0.6005× |
| `rbtree/flux-native` | 6.69 ms | 13.4 ms | 0.499× | 0.000 | faster | 0.5053× |
| `rbtree/rust` | 21.3 ms | 34.7 ms | 0.614× | 0.000 | faster | 0.7157× |
| `rbtree/python` | 216.7 ms | 238.2 ms | 0.910× | 0.000 | faster | 0.9985× |
| `rbtree/erlang` | 79.1 ms | 97.5 ms | 0.811× | 0.000 | faster | 0.9701× |
| `rbtree/elixir` | 135.7 ms | 150.3 ms | 0.903× | 0.000 | faster | 0.9788× |
| `rbtree/go` | 22.3 ms | 22.1 ms | 1.009× | 0.005 | slower | 0.9858× |

Geomean of now / baseline: 0.740×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 67 | 65 | +3.08% |
| `aether_dups` | 44 | 45 | -2.22% |
| `aether_reuses` | 19 | 17 | +11.76% |
| `bytecode_bytes` | 7776 | 7830 | -0.69% |
| `compiler_allocs` | 1996172 | 2080456 | -4.05% |
| `core_size` | 647 | 647 | +0.00% |
| `vm_allocs` | 55638540 | 81997993 | -32.15% |
| `vm_instructions` | 74342720 | 104460666 | -28.83% |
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

- Generated: 2026-12-18 17:45 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree2/flux` | 1.408 s | 28.4 ms | 1.385 s | 1.440 s | 26.6 MiB | 38.26 G | 204.36× |
| `rbtree2/flux-native` | 6.89 ms | 0.88 ms | 6.50 ms | 12.7 ms | 4.6 MiB | 178.2 M | 1.00× |
| `rbtree2/rust` | 22.2 ms | 0.90 ms | 21.1 ms | 24.8 ms | 11.9 MiB | 633.0 M | 3.23× |
| `rbtree2/python` | 217.9 ms | 2.37 ms | 213.5 ms | 221.4 ms | 16.5 MiB | 5.57 G | 31.62× |
| `rbtree2/haskell` | 15.8 ms | 0.58 ms | 13.5 ms | 16.5 ms | 16.3 MiB | 244.7 M | 2.29× |
| `rbtree2/ocaml` | 5.73 ms | 0.13 ms | 5.53 ms | 6.03 ms | 7.0 MiB | 109.3 M | 0.83× |
| `rbtree2/erlang` | 79.1 ms | 0.95 ms | 77.0 ms | 81.1 ms | 69.7 MiB | 1.64 G | 11.48× |
| `rbtree2/elixir` | 134.9 ms | 1.01 ms | 133.3 ms | 136.9 ms | 76.2 MiB | 2.51 G | 19.57× |
| `rbtree2/go` | 22.4 ms | 0.38 ms | 21.7 ms | 23.5 ms | 11.8 MiB | 668.9 M | 3.25× |

VM / native: 204.36×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rbtree2.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rbtree2/flux` | 1.408 s | 2.365 s | 0.596× | 0.081 | within noise | 0.6006× |
| `rbtree2/flux-native` | 6.89 ms | 13.3 ms | 0.517× | 0.000 | faster | 0.5064× |
| `rbtree2/rust` | 22.2 ms | 34.4 ms | 0.647× | 0.000 | faster | 0.7194× |
| `rbtree2/python` | 217.9 ms | 222.9 ms | 0.978× | 0.000 | faster | 0.9995× |
| `rbtree2/erlang` | 79.1 ms | 85.0 ms | 0.930× | 0.000 | faster | 0.9836× |
| `rbtree2/elixir` | 134.9 ms | 142.8 ms | 0.945× | 0.000 | faster | 0.9861× |
| `rbtree2/go` | 22.4 ms | 23.3 ms | 0.961× | 0.000 | faster | 0.9930× |

Geomean of now / baseline: 0.773×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 65 | 64 | +1.56% |
| `aether_dups` | 44 | 45 | -2.22% |
| `aether_reuses` | 19 | 17 | +11.76% |
| `bytecode_bytes` | 7790 | 7836 | -0.59% |
| `compiler_allocs` | 1997726 | 2081052 | -4.00% |
| `core_size` | 653 | 653 | +0.00% |
| `vm_allocs` | 55638540 | 81997993 | -32.15% |
| `vm_instructions` | 74342720 | 104460666 | -28.83% |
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

- Generated: 2026-12-18 17:43 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree_del/flux` | 1.306 s | 5.06 ms | 1.300 s | 1.309 s | 25.3 MiB | 36.71 G | 151.38× |
| `rbtree_del/flux-native` | 8.63 ms | 0.14 ms | 8.33 ms | 8.98 ms | 4.2 MiB | 209.4 M | 1.00× |
| `rbtree_del/rust` | 25.8 ms | 1.60 ms | 23.2 ms | 29.5 ms | 11.1 MiB | 661.3 M | 2.99× |
| `rbtree_del/python` | 210.6 ms | 1.35 ms | 208.2 ms | 213.2 ms | 15.5 MiB | 5.39 G | 24.42× |
| `rbtree_del/haskell` | 15.8 ms | 0.58 ms | 13.5 ms | 16.2 ms | 15.3 MiB | 234.1 M | 1.83× |
| `rbtree_del/ocaml` | 6.47 ms | 0.13 ms | 6.27 ms | 6.80 ms | 7.0 MiB | 117.8 M | 0.75× |
| `rbtree_del/erlang` | 79.5 ms | 0.81 ms | 77.8 ms | 80.9 ms | 70.0 MiB | 1.64 G | 9.21× |
| `rbtree_del/elixir` | 136.0 ms | 1.36 ms | 131.7 ms | 138.5 ms | 76.2 MiB | 2.52 G | 15.77× |
| `rbtree_del/go` | 24.1 ms | 0.40 ms | 23.2 ms | 24.9 ms | 10.7 MiB | 680.3 M | 2.79× |

VM / native: 151.38×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rbtree_del.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rbtree_del/flux` | 1.306 s | 2.464 s | 0.530× | 0.081 | within noise | 0.5670× |
| `rbtree_del/flux-native` | 8.63 ms | 14.7 ms | 0.587× | 0.000 | faster | 0.5914× |
| `rbtree_del/rust` | 25.8 ms | 33.9 ms | 0.759× | 0.000 | faster | 0.7415× |
| `rbtree_del/python` | 210.6 ms | 224.6 ms | 0.938× | 0.000 | faster | 0.9994× |
| `rbtree_del/erlang` | 79.5 ms | 85.4 ms | 0.931× | 0.000 | faster | 0.9817× |
| `rbtree_del/elixir` | 136.0 ms | 142.4 ms | 0.955× | 0.000 | faster | 0.9805× |
| `rbtree_del/go` | 24.1 ms | 23.9 ms | 1.005× | 0.163 | within noise | 0.9931× |

Geomean of now / baseline: 0.793×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 72 | 71 | +1.41% |
| `aether_dups` | 91 | 92 | -1.09% |
| `aether_reuses` | 18 | 18 | +0.00% |
| `bytecode_bytes` | 8932 | 9570 | -6.67% |
| `compiler_allocs` | 2065259 | 2179534 | -5.24% |
| `core_size` | 1053 | 1053 | +0.00% |
| `vm_allocs` | 52929076 | 83534581 | -36.64% |
| `vm_instructions` | 71478110 | 106005037 | -32.57% |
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

- Generated: 2026-12-18 17:43 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 20000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `nbody/flux` | 674.1 ms | 7.26 ms | 668.9 ms | 684.6 ms | 19.0 MiB | 18.43 G | 262.06× |
| `nbody/flux-native` | 2.57 ms | 0.07 ms | 2.47 ms | 2.74 ms | 1.9 MiB | 59.9 M | 1.00× |
| `nbody/rust` | 1.43 ms | 0.05 ms | 1.37 ms | 1.63 ms | 1.8 MiB | 18.2 M | 0.56× |
| `nbody/python` | 111.8 ms | 1.53 ms | 108.3 ms | 116.4 ms | 11.1 MiB | 2.85 G | 43.45× |
| `nbody/haskell` | 15.9 ms | 0.54 ms | 13.7 ms | 16.4 ms | 11.3 MiB | 121.7 M | 6.19× |
| `nbody/ocaml` | 2.90 ms | 0.19 ms | 2.70 ms | 3.55 ms | 4.8 MiB | 57.2 M | 1.13× |
| `nbody/erlang` | 88.2 ms | 0.72 ms | 86.9 ms | 90.0 ms | 60.6 MiB | 1.82 G | 34.31× |
| `nbody/elixir` | 145.5 ms | 1.17 ms | 143.9 ms | 147.6 ms | 67.6 MiB | 2.72 G | 56.55× |
| `nbody/go` | 2.18 ms | 0.12 ms | 1.98 ms | 2.49 ms | 4.3 MiB | 32.4 M | 0.85× |

VM / native: 262.06×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/nbody.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `nbody/flux` | 674.1 ms | 1.847 s | 0.365× | 0.052 | within noise | 0.3602× |
| `nbody/flux-native` | 2.57 ms | 60.0 ms | 0.043× | 0.000 | faster | 0.0340× |
| `nbody/rust` | 1.43 ms | 1.59 ms | 0.903× | 0.000 | faster | 0.9488× |
| `nbody/python` | 111.8 ms | 115.7 ms | 0.966× | 0.000 | faster | 0.9990× |
| `nbody/erlang` | 88.2 ms | 93.8 ms | 0.941× | 0.000 | faster | 0.9814× |
| `nbody/elixir` | 145.5 ms | 152.2 ms | 0.956× | 0.000 | faster | 0.9878× |
| `nbody/go` | 2.18 ms | 2.27 ms | 0.959× | 0.000 | faster | 0.9689× |

Geomean of now / baseline: 0.530×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 87 | 132 | -34.09% |
| `aether_dups` | 5 | 26 | -80.77% |
| `aether_reuses` | 3 | 3 | +0.00% |
| `bytecode_bytes` | 7522 | 8106 | -7.20% |
| `compiler_allocs` | 2053030 | 2120545 | -3.18% |
| `core_size` | 1053 | 864 | +21.88% |
| `vm_allocs` | 15463907 | 59045606 | -73.81% |
| `vm_instructions` | 42843846 | 100706154 | -57.46% |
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

- Generated: 2026-12-18 17:44 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 27 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `tak/flux` | 1.188 s | 19.6 ms | 1.166 s | 1.205 s | 18.1 MiB | 36.28 G | 132.74× |
| `tak/flux-native` | 8.95 ms | 0.17 ms | 8.66 ms | 9.44 ms | 2.0 MiB | 250.2 M | 1.00× |
| `tak/rust` | 9.05 ms | 0.12 ms | 8.84 ms | 9.45 ms | 1.8 MiB | 260.7 M | 1.01× |
| `tak/python` | 574.2 ms | 2.26 ms | 571.1 ms | 577.1 ms | 10.6 MiB | 16.13 G | 64.17× |
| `tak/haskell` | 28.4 ms | 0.47 ms | 26.5 ms | 28.8 ms | 11.3 MiB | 319.6 M | 3.17× |
| `tak/ocaml` | 12.0 ms | 0.33 ms | 10.9 ms | 12.5 ms | 2.5 MiB | 345.2 M | 1.34× |
| `tak/erlang` | 89.1 ms | 5.41 ms | 84.2 ms | 116.6 ms | 60.6 MiB | 1.90 G | 9.95× |
| `tak/elixir` | 148.0 ms | 6.17 ms | 142.7 ms | 165.2 ms | 67.5 MiB | 2.79 G | 16.54× |
| `tak/go` | 11.7 ms | 0.67 ms | 10.9 ms | 13.5 ms | 4.3 MiB | 286.2 M | 1.30× |

VM / native: 132.74×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/tak.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `tak/flux` | 1.188 s | 1.772 s | 0.670× | 0.081 | within noise | 0.7036× |
| `tak/flux-native` | 8.95 ms | 10.8 ms | 0.828× | 0.000 | faster | 0.8933× |
| `tak/rust` | 9.05 ms | 9.62 ms | 0.941× | 0.000 | faster | 0.9963× |
| `tak/python` | 574.2 ms | 606.2 ms | 0.947× | 0.012 | faster | 0.9998× |
| `tak/erlang` | 89.1 ms | 94.3 ms | 0.945× | 0.000 | faster | 0.9798× |
| `tak/elixir` | 148.0 ms | 153.5 ms | 0.964× | 0.000 | faster | 0.9846× |
| `tak/go` | 11.7 ms | 12.2 ms | 0.954× | 0.000 | faster | 0.9964× |

Geomean of now / baseline: 0.886×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 36 | 36 | +0.00% |
| `aether_dups` | 1 | 2 | -50.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6110 | 6108 | +0.03% |
| `compiler_allocs` | 1904030 | 1985694 | -4.11% |
| `core_size` | 304 | 304 | +0.00% |
| `vm_allocs` | 7917817 | 31662351 | -74.99% |
| `vm_instructions` | 130596819 | 142469083 | -8.33% |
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

- Generated: 2026-12-18 17:45 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 5000000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `sfib/flux` | 2.092 s | 23.0 ms | 2.066 s | 2.111 s | 18.1 MiB | 62.22 G | 484.03× |
| `sfib/flux-native` | 4.32 ms | 0.30 ms | 3.74 ms | 4.85 ms | 2.0 MiB | 93.3 M | 1.00× |
| `sfib/rust` | 6.98 ms | 0.58 ms | 6.70 ms | 10.1 ms | 1.8 MiB | 52.6 M | 1.61× |
| `sfib/python` | 598.1 ms | 10.1 ms | 591.1 ms | 615.7 ms | 10.6 MiB | 17.12 G | 138.40× |
| `sfib/haskell` | 15.9 ms | 0.57 ms | 13.7 ms | 16.3 ms | 11.2 MiB | 110.3 M | 3.68× |
| `sfib/ocaml` | 5.63 ms | 0.71 ms | 4.46 ms | 7.00 ms | 2.5 MiB | 135.6 M | 1.30× |
| `sfib/erlang` | 88.7 ms | 1.59 ms | 87.3 ms | 96.4 ms | 60.6 MiB | 1.93 G | 20.52× |
| `sfib/elixir` | 148.5 ms | 6.33 ms | 143.5 ms | 164.3 ms | 67.5 MiB | 2.82 G | 34.35× |
| `sfib/go` | 3.97 ms | 0.34 ms | 3.04 ms | 4.53 ms | 4.3 MiB | 77.0 M | 0.92× |

VM / native: 484.03×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/sfib.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `sfib/flux` | 2.092 s | 2.414 s | 0.867× | 0.081 | within noise | 0.9041× |
| `sfib/flux-native` | 4.32 ms | 6.40 ms | 0.675× | 0.000 | faster | 0.8942× |
| `sfib/rust` | 6.98 ms | 7.39 ms | 0.945× | 0.000 | faster | 0.9813× |
| `sfib/python` | 598.1 ms | 622.2 ms | 0.961× | 0.020 | faster | 0.9940× |
| `sfib/erlang` | 88.7 ms | 96.9 ms | 0.916× | 0.000 | faster | 0.9825× |
| `sfib/elixir` | 148.5 ms | 162.1 ms | 0.916× | 0.000 | faster | 0.9758× |
| `sfib/go` | 3.97 ms | 4.27 ms | 0.931× | 0.001 | faster | 0.9846× |

Geomean of now / baseline: 0.882×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 36 | 36 | +0.00% |
| `aether_dups` | 1 | 2 | -50.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6150 | 6149 | +0.02% |
| `compiler_allocs` | 1905075 | 1986671 | -4.11% |
| `core_size` | 307 | 307 | +0.00% |
| `vm_allocs` | 27780750 | 27780752 | -0.00% |
| `vm_instructions` | 193890793 | 211668574 | -8.40% |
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

- Generated: 2026-12-18 17:46 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree_poly/flux` | 1.664 s | 10.5 ms | 1.654 s | 1.675 s | 26.6 MiB | 47.56 G | 120.37× |
| `rbtree_poly/flux-native` | 13.8 ms | 0.23 ms | 13.3 ms | 14.6 ms | 4.6 MiB | 355.3 M | 1.00× |
| `rbtree_poly/rust` | 19.0 ms | 0.84 ms | 17.8 ms | 20.9 ms | 5.0 MiB | 528.6 M | 1.37× |
| `rbtree_poly/python` | 188.3 ms | 1.47 ms | 185.6 ms | 190.6 ms | 16.3 MiB | 4.61 G | 13.62× |
| `rbtree_poly/haskell` | 15.7 ms | 0.68 ms | 13.5 ms | 16.2 ms | 16.3 MiB | 202.9 M | 1.14× |
| `rbtree_poly/ocaml` | 7.08 ms | 0.17 ms | 6.80 ms | 7.50 ms | 7.0 MiB | 163.4 M | 0.51× |
| `rbtree_poly/koka` | 6.36 ms | 0.11 ms | 6.12 ms | 6.67 ms | 5.1 MiB | 98.2 M | 0.46× |
| `rbtree_poly/erlang` | 80.0 ms | 0.82 ms | 77.7 ms | 81.4 ms | 69.7 MiB | 1.63 G | 5.79× |
| `rbtree_poly/elixir` | 135.4 ms | 0.85 ms | 134.0 ms | 137.4 ms | 75.9 MiB | 2.51 G | 9.80× |
| `rbtree_poly/go` | 22.4 ms | 0.46 ms | 21.5 ms | 24.1 ms | 11.8 MiB | 676.4 M | 1.62× |

VM / native: 120.37×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rbtree_poly.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rbtree_poly/flux` | 1.664 s | 1.637 s | 1.016× | 0.081 | within noise | 1.0000× |
| `rbtree_poly/flux-native` | 13.8 ms | 13.8 ms | 1.002× | 0.434 | within noise | 1.0000× |
| `rbtree_poly/rust` | 19.0 ms | 18.7 ms | 1.016× | 0.004 | slower | 1.0024× |
| `rbtree_poly/python` | 188.3 ms | 185.3 ms | 1.016× | 0.000 | slower | 1.0000× |
| `rbtree_poly/haskell` | 15.7 ms | 16.4 ms | 0.955× | 0.000 | faster | 0.9990× |
| `rbtree_poly/ocaml` | 7.08 ms | 7.08 ms | 1.000× | 0.662 | within noise | 0.9992× |
| `rbtree_poly/koka` | 6.36 ms | 6.36 ms | 1.000× | 0.000 | slower | 1.0005× |
| `rbtree_poly/erlang` | 80.0 ms | 80.7 ms | 0.991× | 0.025 | faster | 0.9898× |
| `rbtree_poly/elixir` | 135.4 ms | 135.8 ms | 0.997× | 0.307 | within noise | 0.9862× |
| `rbtree_poly/go` | 22.4 ms | 22.4 ms | 0.999× | 0.964 | within noise | 0.9927× |

Geomean of now / baseline: 0.999×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 82 | 82 | +0.00% |
| `aether_dups` | 63 | 63 | +0.00% |
| `aether_reuses` | 13 | 13 | +0.00% |
| `bytecode_bytes` | 7629 | 7629 | +0.00% |
| `compiler_allocs` | 2069726 | 2069732 | -0.00% |
| `core_size` | 627 | 627 | +0.00% |
| `vm_allocs` | 66324042 | 66324042 | +0.00% |
| `vm_instructions` | 100699059 | 100699059 | +0.00% |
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

- Generated: 2026-12-18 17:46 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 3 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `lookup/flux` | 1.104 s | 13.1 ms | 1.092 s | 1.118 s | 64.3 MiB | 36.05 G | 116.11× |
| `lookup/flux-native` | 9.51 ms | 0.21 ms | 9.09 ms | 9.96 ms | 32.6 MiB | 138.2 M | 1.00× |
| `lookup/rust` | 8.07 ms | 0.32 ms | 7.56 ms | 8.73 ms | 17.2 MiB | 186.1 M | 0.85× |
| `lookup/python` | 260.6 ms | 4.63 ms | 252.6 ms | 266.2 ms | 103.6 MiB | 6.25 G | 27.41× |
| `lookup/haskell` | 28.8 ms | 1.92 ms | 26.3 ms | 41.1 ms | 55.2 MiB | 597.3 M | 3.03× |
| `lookup/ocaml` | 18.1 ms | 1.16 ms | 16.6 ms | 21.0 ms | 26.7 MiB | 480.4 M | 1.91× |
| `lookup/koka` | 9.25 ms | 0.16 ms | 8.94 ms | 9.67 ms | 25.8 MiB | 133.0 M | 0.97× |
| `lookup/erlang` | 91.2 ms | 1.28 ms | 89.0 ms | 95.0 ms | 119.0 MiB | 1.82 G | 9.60× |
| `lookup/elixir` | 153.8 ms | 4.13 ms | 150.7 ms | 167.8 ms | 124.6 MiB | 2.85 G | 16.18× |
| `lookup/go` | 18.4 ms | 1.43 ms | 16.6 ms | 21.2 ms | 21.5 MiB | 660.3 M | 1.94× |

VM / native: 116.11×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/lookup.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `lookup/flux` | 1.104 s | 1.124 s | 0.982× | 0.190 | within noise | 0.9994× |
| `lookup/flux-native` | 9.51 ms | 10.1 ms | 0.945× | 0.000 | faster | 0.9847× |
| `lookup/rust` | 8.07 ms | 8.83 ms | 0.914× | 0.000 | faster | 0.9947× |
| `lookup/python` | 260.6 ms | 260.5 ms | 1.000× | 0.793 | within noise | 0.9980× |
| `lookup/haskell` | 28.8 ms | 29.8 ms | 0.967× | 0.000 | faster | 0.9947× |
| `lookup/ocaml` | 18.1 ms | 18.4 ms | 0.988× | 0.031 | faster | 0.9975× |
| `lookup/koka` | 9.25 ms | 9.94 ms | 0.930× | 0.000 | faster | 0.9868× |
| `lookup/erlang` | 91.2 ms | 92.9 ms | 0.982× | 0.000 | faster | 0.9874× |
| `lookup/elixir` | 153.8 ms | 155.6 ms | 0.989× | 0.001 | faster | 0.9881× |
| `lookup/go` | 18.4 ms | 18.9 ms | 0.975× | 0.005 | faster | 1.0010× |

Geomean of now / baseline: 0.967×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 2 | 2 | +0.00% |
| `aether_drops` | 44 | 44 | +0.00% |
| `aether_dups` | 3 | 3 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6231 | 6231 | +0.00% |
| `compiler_allocs` | 1916568 | 1916717 | -0.01% |
| `core_size` | 338 | 338 | +0.00% |
| `vm_allocs` | 44003002 | 44003002 | +0.00% |
| `vm_instructions` | 89001991 | 89001991 | +0.00% |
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

- Generated: 2026-12-18 17:46 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 800 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `pyth/flux` | 701.9 ms | 10.6 ms | 691.5 ms | 711.8 ms | 18.4 MiB | 21.38 G | 420.44× |
| `pyth/flux-native` | 1.67 ms | 0.08 ms | 1.54 ms | 1.88 ms | 2.0 MiB | 25.1 M | 1.00× |
| `pyth/rust` | 1.53 ms | 0.05 ms | 1.44 ms | 1.65 ms | 1.8 MiB | 23.7 M | 0.92× |
| `pyth/python` | 146.7 ms | 2.61 ms | 142.2 ms | 151.6 ms | 10.7 MiB | 4.23 G | 87.85× |
| `pyth/haskell` | 15.9 ms | 0.50 ms | 14.4 ms | 16.4 ms | 11.3 MiB | 157.1 M | 9.53× |
| `pyth/ocaml` | 3.92 ms | 0.16 ms | 3.67 ms | 4.51 ms | 4.7 MiB | 100.8 M | 2.35× |
| `pyth/koka` | 4.42 ms | 0.61 ms | 4.08 ms | 7.30 ms | 2.8 MiB | 86.4 M | 2.65× |
| `pyth/erlang` | 77.7 ms | 0.79 ms | 76.3 ms | 79.7 ms | 60.5 MiB | 1.65 G | 46.54× |
| `pyth/elixir` | 134.4 ms | 0.85 ms | 133.2 ms | 136.3 ms | 67.6 MiB | 2.54 G | 80.49× |
| `pyth/go` | 3.16 ms | 0.23 ms | 2.82 ms | 3.73 ms | 4.3 MiB | 56.3 M | 1.90× |

VM / native: 420.44×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/pyth.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `pyth/flux` | 701.9 ms | 752.9 ms | 0.932× | 0.112 | within noise | 0.9986× |
| `pyth/flux-native` | 1.67 ms | 1.69 ms | 0.990× | 0.907 | within noise | 1.0024× |
| `pyth/rust` | 1.53 ms | 1.58 ms | 0.968× | 0.103 | within noise | 1.0033× |
| `pyth/python` | 146.7 ms | 167.0 ms | 0.878× | 0.000 | faster | 0.9973× |
| `pyth/haskell` | 15.9 ms | 16.3 ms | 0.976× | 0.009 | faster | 0.9982× |
| `pyth/ocaml` | 3.92 ms | 4.04 ms | 0.972× | 0.844 | within noise | 1.0006× |
| `pyth/koka` | 4.42 ms | 4.25 ms | 1.041× | 0.206 | within noise | 1.0007× |
| `pyth/erlang` | 77.7 ms | 78.8 ms | 0.986× | 0.000 | faster | 0.9897× |
| `pyth/elixir` | 134.4 ms | 136.6 ms | 0.983× | 0.000 | faster | 0.9905× |
| `pyth/go` | 3.16 ms | 3.14 ms | 1.008× | 0.997 | within noise | 1.0014× |

Geomean of now / baseline: 0.972×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 2 | 2 | +0.00% |
| `aether_drops` | 47 | 47 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6316 | 6316 | +0.00% |
| `compiler_allocs` | 1928900 | 1928836 | +0.00% |
| `core_size` | 463 | 463 | +0.00% |
| `vm_allocs` | 17439637 | 17439637 | +0.00% |
| `vm_instructions` | 63173326 | 63173326 | +0.00% |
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

- Generated: 2026-12-18 17:47 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 20 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `hamming/flux` | 951.4 ms | 14.3 ms | 936.2 ms | 964.6 ms | 22.4 MiB | 29.01 G | 56.59× |
| `hamming/flux-native` | 16.8 ms | 0.17 ms | 16.4 ms | 17.3 ms | 2.8 MiB | 171.1 M | 1.00× |
| `hamming/rust` | 36.7 ms | 0.76 ms | 35.3 ms | 38.1 ms | 3.4 MiB | 613.3 M | 2.18× |
| `hamming/python` | 174.7 ms | 3.34 ms | 165.8 ms | 179.7 ms | 11.6 MiB | 4.84 G | 10.39× |
| `hamming/haskell` | 15.9 ms | 0.56 ms | 13.6 ms | 16.3 ms | 13.2 MiB | 143.5 M | 0.94× |
| `hamming/ocaml` | 12.3 ms | 0.16 ms | 12.1 ms | 12.9 ms | 6.1 MiB | 98.5 M | 0.73× |
| `hamming/koka` | 6.62 ms | 0.17 ms | 6.34 ms | 7.14 ms | 3.1 MiB | 124.6 M | 0.39× |
| `hamming/erlang` | 86.9 ms | 1.61 ms | 84.8 ms | 92.2 ms | 63.9 MiB | 1.63 G | 5.17× |
| `hamming/elixir` | 146.8 ms | 7.69 ms | 142.6 ms | 169.3 ms | 71.0 MiB | 2.53 G | 8.73× |
| `hamming/go` | 22.7 ms | 0.33 ms | 22.0 ms | 23.4 ms | 12.2 MiB | 438.9 M | 1.35× |

VM / native: 56.59×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/hamming.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `hamming/flux` | 951.4 ms | 961.6 ms | 0.989× | 0.663 | within noise | 0.9999× |
| `hamming/flux-native` | 16.8 ms | 17.0 ms | 0.992× | 0.002 | faster | 1.0001× |
| `hamming/rust` | 36.7 ms | 36.4 ms | 1.007× | 0.009 | slower | 1.0026× |
| `hamming/python` | 174.7 ms | 174.6 ms | 1.001× | 0.235 | within noise | 1.0000× |
| `hamming/haskell` | 15.9 ms | 15.7 ms | 1.008× | 0.000 | slower | 1.0003× |
| `hamming/ocaml` | 12.3 ms | 12.4 ms | 0.997× | 0.155 | within noise | 1.0005× |
| `hamming/koka` | 6.62 ms | 6.71 ms | 0.987× | 0.026 | faster | 1.0004× |
| `hamming/erlang` | 86.9 ms | 87.2 ms | 0.997× | 0.175 | within noise | 0.9914× |
| `hamming/elixir` | 146.8 ms | 149.7 ms | 0.981× | 0.002 | faster | 0.9915× |
| `hamming/go` | 22.7 ms | 23.7 ms | 0.959× | 0.000 | faster | 1.0108× |

Geomean of now / baseline: 0.992×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 2 | 2 | +0.00% |
| `aether_drops` | 45 | 45 | +0.00% |
| `aether_dups` | 8 | 8 | +0.00% |
| `aether_reuses` | 3 | 3 | +0.00% |
| `bytecode_bytes` | 6385 | 6385 | +0.00% |
| `compiler_allocs` | 1926952 | 1927030 | -0.00% |
| `core_size` | 388 | 388 | +0.00% |
| `vm_allocs` | 48100752 | 48100752 | +0.00% |
| `vm_instructions` | 57276395 | 57276395 | +0.00% |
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

- Generated: 2026-12-19 09:59 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200 (smoke)
- Toolchains: flux 69aaadeb; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `exp3_8/flux` | 1.286 s | 12.7 ms | 1.274 s | 1.299 s | 18.7 MiB | 42.50 G | 82.74× |
| `exp3_8/flux-native` | 15.5 ms | 2.15 ms | 14.3 ms | 24.7 ms | 2.0 MiB | 335.2 M | 1.00× |
| `exp3_8/rust` | 49.9 ms | 2.03 ms | 47.7 ms | 57.2 ms | 2.5 MiB | 1.11 G | 3.21× |
| `exp3_8/python` | 296.8 ms | 3.24 ms | 291.1 ms | 303.2 ms | 10.6 MiB | 7.38 G | 19.10× |
| `exp3_8/haskell` | 17.0 ms | 2.26 ms | 14.4 ms | 31.2 ms | 11.0 MiB | 236.5 M | 1.09× |
| `exp3_8/ocaml` | 7.21 ms | 0.73 ms | 6.17 ms | 9.63 ms | 5.1 MiB | 149.6 M | 0.46× |
| `exp3_8/koka` | 14.4 ms | 1.23 ms | 12.5 ms | 16.7 ms | 2.8 MiB | 245.1 M | 0.92× |
| `exp3_8/erlang` | 178.5 ms | 78.0 ms | 111.8 ms | 334.1 ms | 62.9 MiB | 2.19 G | 11.49× |
| `exp3_8/elixir` | 175.3 ms | 20.1 ms | 165.1 ms | 236.9 ms | 69.0 MiB | 2.99 G | 11.28× |
| `exp3_8/go` | 20.2 ms | 1.45 ms | 18.7 ms | 27.5 ms | 10.5 MiB | 427.7 M | 1.30× |

VM / native: 82.74×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/exp3_8.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `exp3_8/flux` | 1.286 s | 1.282 s | 1.003× | 1.000 | within noise | 0.9999× |
| `exp3_8/flux-native` | 15.5 ms | 14.7 ms | 1.058× | 0.045 | slower | 1.0005× |
| `exp3_8/rust` | 49.9 ms | 49.9 ms | 1.001× | 0.208 | within noise | 1.0001× |
| `exp3_8/python` | 296.8 ms | 298.5 ms | 0.994× | 0.385 | within noise | 0.9997× |
| `exp3_8/haskell` | 17.0 ms | 16.0 ms | 1.064× | 0.000 | slower | 1.0022× |
| `exp3_8/ocaml` | 7.21 ms | 6.57 ms | 1.098× | 0.000 | slower | 1.0007× |
| `exp3_8/koka` | 14.4 ms | 12.6 ms | 1.135× | 0.000 | slower | 1.0016× |
| `exp3_8/erlang` | 178.5 ms | 96.1 ms | 1.858× | 0.000 | slower | 1.0532× |
| `exp3_8/elixir` | 175.3 ms | 155.1 ms | 1.130× | 0.000 | slower | 0.9999× |
| `exp3_8/go` | 20.2 ms | 18.7 ms | 1.077× | 0.000 | slower | 1.0176× |

Geomean of now / baseline: 1.122×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 43 | 43 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 1 | 1 | +0.00% |
| `bytecode_bytes` | 6353 | 6353 | +0.00% |
| `compiler_allocs` | 1920022 | 1920116 | -0.00% |
| `core_size` | 363 | 363 | +0.00% |
| `vm_allocs` | 69909586 | 69909586 | +0.00% |
| `vm_instructions` | 75830495 | 75830495 | +0.00% |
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

- Generated: 2026-12-19 09:59 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 10 (smoke)
- Toolchains: flux 69aaadeb; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `clausify/flux` | 1.171 s | 20.7 ms | 1.148 s | 1.185 s | 24.2 MiB | 32.70 G | 107.36× |
| `clausify/flux-native` | 10.9 ms | 0.21 ms | 10.5 ms | 11.4 ms | 3.4 MiB | 211.5 M | 1.00× |
| `clausify/rust` | 23.7 ms | 0.56 ms | 22.7 ms | 25.0 ms | 5.2 MiB | 590.0 M | 2.17× |
| `clausify/python` | 306.9 ms | 8.17 ms | 299.0 ms | 321.4 ms | 19.5 MiB | 7.50 G | 28.13× |
| `clausify/haskell` | 16.0 ms | 0.25 ms | 15.3 ms | 16.5 ms | 12.0 MiB | 148.9 M | 1.47× |
| `clausify/ocaml` | 14.1 ms | 0.26 ms | 13.5 ms | 14.6 ms | 7.9 MiB | 317.3 M | 1.29× |
| `clausify/koka` | 9.09 ms | 0.19 ms | 8.74 ms | 9.50 ms | 4.4 MiB | 179.4 M | 0.83× |
| `clausify/erlang` | 91.8 ms | 6.14 ms | 88.6 ms | 116.6 ms | 86.4 MiB | 1.84 G | 8.41× |
| `clausify/elixir` | 150.8 ms | 2.91 ms | 147.5 ms | 159.0 ms | 91.6 MiB | 2.75 G | 13.82× |
| `clausify/go` | 17.6 ms | 1.51 ms | 16.1 ms | 23.8 ms | 10.9 MiB | 435.4 M | 1.61× |

VM / native: 107.36×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/clausify.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `clausify/flux` | 1.171 s | 1.106 s | 1.059× | 0.081 | within noise | 1.0006× |
| `clausify/flux-native` | 10.9 ms | 10.8 ms | 1.011× | 0.009 | slower | 1.0000× |
| `clausify/rust` | 23.7 ms | 23.6 ms | 1.005× | 0.120 | within noise | 1.0005× |
| `clausify/python` | 306.9 ms | 293.8 ms | 1.045× | 0.001 | slower | 1.0002× |
| `clausify/haskell` | 16.0 ms | 15.9 ms | 1.008× | 0.002 | slower | 0.9989× |
| `clausify/ocaml` | 14.1 ms | 14.3 ms | 0.989× | 0.956 | within noise | 0.9997× |
| `clausify/koka` | 9.09 ms | 8.97 ms | 1.013× | 0.003 | slower | 0.9999× |
| `clausify/erlang` | 91.8 ms | 91.4 ms | 1.004× | 0.817 | within noise | 1.0019× |
| `clausify/elixir` | 150.8 ms | 149.7 ms | 1.008× | 0.095 | within noise | 1.0021× |
| `clausify/go` | 17.6 ms | 17.2 ms | 1.018× | 0.368 | within noise | 0.9800× |

Geomean of now / baseline: 1.016×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 5 | 5 | +0.00% |
| `aether_drops` | 66 | 66 | +0.00% |
| `aether_dups` | 53 | 53 | +0.00% |
| `aether_reuses` | 10 | 10 | +0.00% |
| `bytecode_bytes` | 7980 | 7980 | +0.00% |
| `compiler_allocs` | 2044063 | 2044152 | -0.00% |
| `core_size` | 922 | 922 | +0.00% |
| `vm_allocs` | 50421236 | 50421236 | +0.00% |
| `vm_instructions` | 62533747 | 62533747 | +0.00% |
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

- Generated: 2026-12-19 09:59 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 40 (smoke)
- Toolchains: flux 69aaadeb; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `lambda/flux` | 1.160 s | 15.5 ms | 1.149 s | 1.178 s | 17.9 MiB | 34.97 G | 100.35× |
| `lambda/flux-native` | 11.6 ms | 0.29 ms | 11.1 ms | 12.4 ms | 1.7 MiB | 313.6 M | 1.00× |
| `lambda/rust` | 8.26 ms | 0.20 ms | 7.97 ms | 8.94 ms | 1.7 MiB | 205.2 M | 0.72× |
| `lambda/python` | 243.0 ms | 4.80 ms | 233.4 ms | 252.0 ms | 9.9 MiB | 6.48 G | 21.02× |
| `lambda/haskell` | 15.8 ms | 0.42 ms | 14.0 ms | 16.9 ms | 11.0 MiB | 155.6 M | 1.37× |
| `lambda/ocaml` | 5.25 ms | 0.15 ms | 4.96 ms | 5.66 ms | 4.5 MiB | 105.2 M | 0.45× |
| `lambda/koka` | 9.14 ms | 0.22 ms | 8.72 ms | 9.72 ms | 2.5 MiB | 236.9 M | 0.79× |
| `lambda/erlang` | 80.3 ms | 1.25 ms | 78.2 ms | 83.9 ms | 59.2 MiB | 1.66 G | 6.95× |
| `lambda/elixir` | 145.1 ms | 7.82 ms | 138.2 ms | 160.5 ms | 65.9 MiB | 2.57 G | 12.55× |
| `lambda/go` | 13.0 ms | 0.84 ms | 12.0 ms | 16.9 ms | 10.2 MiB | 278.1 M | 1.12× |

VM / native: 100.35×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/lambda.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `lambda/flux` | 1.160 s | 1.153 s | 1.006× | 1.000 | within noise | 1.0001× |
| `lambda/flux-native` | 11.6 ms | 11.3 ms | 1.022× | 0.000 | slower | 1.0001× |
| `lambda/rust` | 8.26 ms | 8.26 ms | 1.000× | 0.764 | within noise | 0.9997× |
| `lambda/python` | 243.0 ms | 236.6 ms | 1.027× | 0.001 | slower | 1.0002× |
| `lambda/haskell` | 15.8 ms | 15.9 ms | 0.996× | 0.288 | within noise | 0.9998× |
| `lambda/ocaml` | 5.25 ms | 5.40 ms | 0.973× | 0.009 | faster | 0.9996× |
| `lambda/koka` | 9.14 ms | 9.08 ms | 1.008× | 0.112 | within noise | 1.0000× |
| `lambda/erlang` | 80.3 ms | 80.7 ms | 0.995× | 0.468 | within noise | 1.0018× |
| `lambda/elixir` | 145.1 ms | 140.0 ms | 1.036× | 0.005 | slower | 1.0016× |
| `lambda/go` | 13.0 ms | 13.0 ms | 0.996× | 0.173 | within noise | 0.9988× |

Geomean of now / baseline: 1.006×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 2 | 2 | +0.00% |
| `aether_drops` | 57 | 57 | +0.00% |
| `aether_dups` | 18 | 18 | +0.00% |
| `aether_reuses` | 3 | 3 | +0.00% |
| `bytecode_bytes` | 6753 | 6753 | +0.00% |
| `compiler_allocs` | 1955447 | 1955557 | -0.01% |
| `core_size` | 521 | 521 | +0.00% |
| `vm_allocs` | 51935843 | 51935843 | +0.00% |
| `vm_instructions` | 74786701 | 74786701 | +0.00% |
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

- Generated: 2026-12-19 10:00 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200 (smoke)
- Toolchains: flux 69aaadeb; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `life/flux` | 1.275 s | 14.0 ms | 1.262 s | 1.290 s | 18.3 MiB | 38.73 G | 97.18× |
| `life/flux-native` | 13.1 ms | 0.61 ms | 12.4 ms | 15.7 ms | 1.8 MiB | 365.9 M | 1.00× |
| `life/rust` | 31.6 ms | 0.97 ms | 30.1 ms | 34.1 ms | 1.9 MiB | 730.6 M | 2.41× |
| `life/python` | 200.9 ms | 2.03 ms | 198.6 ms | 205.7 ms | 10.2 MiB | 4.68 G | 15.31× |
| `life/haskell` | 15.9 ms | 0.54 ms | 14.2 ms | 17.3 ms | 11.0 MiB | 187.6 M | 1.21× |
| `life/ocaml` | 11.1 ms | 0.74 ms | 9.49 ms | 12.3 ms | 5.1 MiB | 130.4 M | 0.85× |
| `life/koka` | 7.12 ms | 0.09 ms | 6.97 ms | 7.39 ms | 2.6 MiB | 148.1 M | 0.54× |
| `life/erlang` | 82.9 ms | 1.58 ms | 80.7 ms | 89.5 ms | 59.6 MiB | 1.66 G | 6.32× |
| `life/elixir` | 144.9 ms | 4.71 ms | 139.7 ms | 158.7 ms | 66.2 MiB | 2.58 G | 11.04× |
| `life/go` | 18.8 ms | 0.26 ms | 18.2 ms | 19.4 ms | 10.4 MiB | 443.4 M | 1.43× |

VM / native: 97.18×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/life.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `life/flux` | 1.275 s | 1.253 s | 1.018× | 0.081 | within noise | 0.9999× |
| `life/flux-native` | 13.1 ms | 12.7 ms | 1.037× | 0.000 | slower | 1.0001× |
| `life/rust` | 31.6 ms | 31.9 ms | 0.990× | 0.106 | within noise | 0.9862× |
| `life/python` | 200.9 ms | 197.7 ms | 1.017× | 0.001 | slower | 1.0000× |
| `life/haskell` | 15.9 ms | 15.8 ms | 1.005× | 0.368 | within noise | 0.9979× |
| `life/ocaml` | 11.1 ms | 10.8 ms | 1.031× | 0.007 | slower | 0.9994× |
| `life/koka` | 7.12 ms | 7.11 ms | 1.000× | 1.000 | within noise | 0.9999× |
| `life/erlang` | 82.9 ms | 83.2 ms | 0.997× | 0.870 | within noise | 0.9975× |
| `life/elixir` | 144.9 ms | 142.7 ms | 1.016× | 0.020 | slower | 1.0014× |
| `life/go` | 18.8 ms | 18.7 ms | 1.007× | 0.012 | slower | 1.0000× |

Geomean of now / baseline: 1.012×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 7 | 7 | +0.00% |
| `aether_drops` | 79 | 79 | +0.00% |
| `aether_dups` | 24 | 24 | +0.00% |
| `aether_reuses` | 7 | 7 | +0.00% |
| `bytecode_bytes` | 7115 | 7115 | +0.00% |
| `compiler_allocs` | 1995441 | 1995369 | +0.00% |
| `core_size` | 663 | 663 | +0.00% |
| `vm_allocs` | 54464503 | 54464503 | +0.00% |
| `vm_instructions` | 93074236 | 93074236 | +0.00% |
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

- Generated: 2026-12-19 10:00 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 128 (smoke)
- Toolchains: flux 69aaadeb; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `knights/flux` | 1.073 s | 8.13 ms | 1.064 s | 1.079 s | 18.1 MiB | 34.06 G | 207.32× |
| `knights/flux-native` | 5.18 ms | 0.41 ms | 4.70 ms | 6.47 ms | 1.7 MiB | 56.9 M | 1.00× |
| `knights/rust` | 4.49 ms | 0.13 ms | 4.22 ms | 4.87 ms | 1.6 MiB | 35.4 M | 0.87× |
| `knights/python` | 97.2 ms | 3.55 ms | 90.8 ms | 103.5 ms | 9.7 MiB | 2.56 G | 18.77× |
| `knights/haskell` | 15.7 ms | 0.55 ms | 13.5 ms | 16.9 ms | 10.9 MiB | 97.9 M | 3.03× |
| `knights/ocaml` | 5.30 ms | 0.10 ms | 5.13 ms | 5.58 ms | 2.5 MiB | 64.5 M | 1.02× |
| `knights/koka` | 6.46 ms | 0.13 ms | 6.25 ms | 6.82 ms | 2.5 MiB | 127.8 M | 1.25× |
| `knights/erlang` | 82.4 ms | 3.15 ms | 78.5 ms | 94.1 ms | 59.2 MiB | 1.60 G | 15.93× |
| `knights/elixir` | 143.2 ms | 4.98 ms | 138.5 ms | 154.5 ms | 65.6 MiB | 2.51 G | 27.67× |
| `knights/go` | 5.57 ms | 0.14 ms | 5.25 ms | 5.81 ms | 4.2 MiB | 40.1 M | 1.08× |

VM / native: 207.32×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/knights.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `knights/flux` | 1.073 s | 1.064 s | 1.009× | 0.663 | within noise | 1.0000× |
| `knights/flux-native` | 5.18 ms | 4.80 ms | 1.079× | 0.000 | slower | 1.0015× |
| `knights/rust` | 4.49 ms | 4.56 ms | 0.984× | 0.107 | within noise | 0.9999× |
| `knights/python` | 97.2 ms | 94.4 ms | 1.029× | 0.002 | slower | 1.0001× |
| `knights/haskell` | 15.7 ms | 15.4 ms | 1.019× | 0.000 | slower | 1.0001× |
| `knights/ocaml` | 5.30 ms | 5.45 ms | 0.972× | 0.084 | within noise | 0.9998× |
| `knights/koka` | 6.46 ms | 6.41 ms | 1.008× | 0.083 | within noise | 0.9999× |
| `knights/erlang` | 82.4 ms | 80.7 ms | 1.021× | 0.005 | slower | 0.9973× |
| `knights/elixir` | 143.2 ms | 148.0 ms | 0.968× | 0.328 | within noise | 0.9941× |
| `knights/go` | 5.57 ms | 6.37 ms | 0.875× | 0.000 | faster | 0.9950× |

Geomean of now / baseline: 0.995×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 1 | 1 | +0.00% |
| `aether_drops` | 42 | 42 | +0.00% |
| `aether_dups` | 3 | 3 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6820 | 6820 | +0.00% |
| `compiler_allocs` | 1961654 | 1961743 | -0.00% |
| `core_size` | 676 | 676 | +0.00% |
| `vm_allocs` | 44032351 | 44032351 | +0.00% |
| `vm_instructions` | 84924590 | 84924590 | +0.00% |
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

- Generated: 2026-12-19 10:01 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 4 (smoke)
- Toolchains: flux 69aaadeb; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `boyer/flux` | 1.222 s | 21.6 ms | 1.206 s | 1.247 s | 24.5 MiB | 34.40 G | 109.21× |
| `boyer/flux-native` | 11.2 ms | 0.80 ms | 10.5 ms | 14.7 ms | 3.3 MiB | 279.1 M | 1.00× |
| `boyer/rust` | 9.96 ms | 0.58 ms | 9.43 ms | 11.7 ms | 3.4 MiB | 243.2 M | 0.89× |
| `boyer/python` | 209.2 ms | 4.17 ms | 203.8 ms | 218.9 ms | 15.6 MiB | 4.82 G | 18.69× |
| `boyer/haskell` | 15.6 ms | 0.68 ms | 13.2 ms | 16.4 ms | 12.0 MiB | 166.6 M | 1.39× |
| `boyer/ocaml` | 7.55 ms | 0.15 ms | 7.33 ms | 8.00 ms | 6.5 MiB | 175.1 M | 0.67× |
| `boyer/koka` | 8.63 ms | 0.26 ms | 8.35 ms | 9.41 ms | 3.7 MiB | 207.6 M | 0.77× |
| `boyer/erlang` | 92.3 ms | 4.97 ms | 82.8 ms | 106.4 ms | 68.7 MiB | 1.71 G | 8.25× |
| `boyer/elixir` | 147.5 ms | 7.95 ms | 140.8 ms | 163.0 ms | 75.6 MiB | 2.62 G | 13.18× |
| `boyer/go` | 11.7 ms | 0.70 ms | 10.8 ms | 14.3 ms | 10.5 MiB | 304.1 M | 1.04× |

VM / native: 109.21×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/boyer.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `boyer/flux` | 1.222 s | 1.202 s | 1.017× | 0.190 | within noise | 1.0001× |
| `boyer/flux-native` | 11.2 ms | 10.8 ms | 1.038× | 0.000 | slower | 1.0001× |
| `boyer/rust` | 9.96 ms | 9.61 ms | 1.037× | 0.000 | slower | 1.0001× |
| `boyer/python` | 209.2 ms | 207.4 ms | 1.009× | 0.029 | slower | 1.0001× |
| `boyer/haskell` | 15.6 ms | 15.8 ms | 0.988× | 0.013 | faster | 1.0007× |
| `boyer/ocaml` | 7.55 ms | 7.61 ms | 0.992× | 0.022 | faster | 1.0001× |
| `boyer/koka` | 8.63 ms | 8.64 ms | 0.999× | 0.728 | within noise | 1.0000× |
| `boyer/erlang` | 92.3 ms | 85.3 ms | 1.083× | 0.000 | slower | 0.9996× |
| `boyer/elixir` | 147.5 ms | 147.8 ms | 0.998× | 0.309 | within noise | 0.9988× |
| `boyer/go` | 11.7 ms | 11.5 ms | 1.016× | 0.178 | within noise | 1.0002× |

Geomean of now / baseline: 1.017×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 6 | 6 | +0.00% |
| `aether_drops` | 88 | 88 | +0.00% |
| `aether_dups` | 28 | 28 | +0.00% |
| `aether_reuses` | 3 | 3 | +0.00% |
| `bytecode_bytes` | 11660 | 11660 | +0.00% |
| `compiler_allocs` | 2631527 | 2631588 | -0.00% |
| `core_size` | 3016 | 3016 | +0.00% |
| `vm_allocs` | 54184312 | 54184312 | +0.00% |
| `vm_instructions` | 69459581 | 69459581 | +0.00% |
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

- Generated: 2026-12-19 10:01 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2 (smoke)
- Toolchains: flux 69aaadeb; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `constraints/flux` | 946.7 ms | 12.0 ms | 936.9 ms | 960.1 ms | 19.2 MiB | 26.41 G | 96.75× |
| `constraints/flux-native` | 9.78 ms | 0.23 ms | 9.35 ms | 10.4 ms | 1.7 MiB | 204.7 M | 1.00× |
| `constraints/rust` | 12.0 ms | 0.67 ms | 11.2 ms | 14.1 ms | 1.8 MiB | 303.0 M | 1.22× |
| `constraints/python` | 141.3 ms | 3.42 ms | 136.6 ms | 149.9 ms | 10.7 MiB | 3.50 G | 14.44× |
| `constraints/haskell` | 15.8 ms | 0.88 ms | 13.4 ms | 18.1 ms | 10.9 MiB | 118.2 M | 1.61× |
| `constraints/ocaml` | 4.79 ms | 0.12 ms | 4.61 ms | 5.07 ms | 4.5 MiB | 73.2 M | 0.49× |
| `constraints/koka` | 8.50 ms | 0.44 ms | 8.00 ms | 10.8 ms | 2.6 MiB | 163.0 M | 0.87× |
| `constraints/erlang` | 81.7 ms | 2.41 ms | 78.7 ms | 90.5 ms | 59.2 MiB | 1.63 G | 8.35× |
| `constraints/elixir` | 144.3 ms | 4.86 ms | 138.8 ms | 155.5 ms | 66.1 MiB | 2.55 G | 14.75× |
| `constraints/go` | 9.69 ms | 0.21 ms | 9.33 ms | 10.1 ms | 9.8 MiB | 203.9 M | 0.99× |

VM / native: 96.75×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/constraints.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `constraints/flux` | 946.7 ms | 917.1 ms | 1.032× | 0.081 | within noise | 1.0002× |
| `constraints/flux-native` | 9.78 ms | 9.68 ms | 1.010× | 0.038 | slower | 0.9999× |
| `constraints/rust` | 12.0 ms | 11.6 ms | 1.029× | 0.000 | slower | 1.0007× |
| `constraints/python` | 141.3 ms | 138.5 ms | 1.020× | 0.002 | slower | 1.0000× |
| `constraints/haskell` | 15.8 ms | 16.0 ms | 0.983× | 0.754 | within noise | 0.9997× |
| `constraints/ocaml` | 4.79 ms | 5.32 ms | 0.901× | 0.000 | faster | 0.9987× |
| `constraints/koka` | 8.50 ms | 8.20 ms | 1.036× | 0.000 | slower | 1.0001× |
| `constraints/erlang` | 81.7 ms | 81.6 ms | 1.001× | 0.593 | within noise | 0.9985× |
| `constraints/elixir` | 144.3 ms | 139.7 ms | 1.033× | 0.000 | slower | 1.0014× |
| `constraints/go` | 9.69 ms | 9.59 ms | 1.011× | 0.023 | slower | 1.0006× |

Geomean of now / baseline: 1.005×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 11 | 11 | +0.00% |
| `aether_drops` | 102 | 102 | +0.00% |
| `aether_dups` | 53 | 53 | +0.00% |
| `aether_reuses` | 6 | 6 | +0.00% |
| `bytecode_bytes` | 8497 | 8497 | +0.00% |
| `compiler_allocs` | 2154846 | 2154961 | -0.01% |
| `core_size` | 1590 | 1590 | +0.00% |
| `vm_allocs` | 36192940 | 36192940 | +0.00% |
| `vm_instructions` | 60834660 | 60834660 | +0.00% |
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

- Generated: 2026-12-19 10:01 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 8 (smoke)
- Toolchains: flux 69aaadeb; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `fannkuch_redux/flux` | 662.4 ms | 9.70 ms | 649.3 ms | 671.4 ms | 18.1 MiB | 18.90 G | 83.66× |
| `fannkuch_redux/flux-native` | 7.92 ms | 0.17 ms | 7.55 ms | 8.31 ms | 1.7 MiB | 162.7 M | 1.00× |
| `fannkuch_redux/rust` | 2.18 ms | 0.09 ms | 2.05 ms | 2.48 ms | 1.6 MiB | 22.3 M | 0.28× |
| `fannkuch_redux/python` | 45.0 ms | 1.73 ms | 43.0 ms | 49.7 ms | 9.6 MiB | 945.7 M | 5.69× |
| `fannkuch_redux/haskell` | 15.7 ms | 0.82 ms | 13.4 ms | 17.2 ms | 11.0 MiB | 85.6 M | 1.99× |
| `fannkuch_redux/ocaml` | 2.83 ms | 0.16 ms | 2.64 ms | 3.47 ms | 2.3 MiB | 43.5 M | 0.36× |
| `fannkuch_redux/koka` | 15.0 ms | 0.61 ms | 14.5 ms | 18.0 ms | 2.7 MiB | 425.3 M | 1.89× |
| `fannkuch_redux/erlang` | 86.8 ms | 2.87 ms | 83.8 ms | 94.8 ms | 59.2 MiB | 1.80 G | 10.96× |
| `fannkuch_redux/elixir` | 147.1 ms | 5.62 ms | 142.8 ms | 166.4 ms | 65.7 MiB | 2.67 G | 18.58× |
| `fannkuch_redux/go` | 2.66 ms | 0.14 ms | 2.43 ms | 3.02 ms | 4.0 MiB | 28.4 M | 0.34× |

VM / native: 83.66×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 55 | – | – |
| `aether_dups` | 11 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 6653 | – | – |
| `compiler_allocs` | 1968933 | – | – |
| `core_size` | 639 | – | – |
| `vm_allocs` | 22680739 | – | – |
| `vm_instructions` | 40635247 | – | – |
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

- Generated: 2026-12-19 10:02 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200 (smoke)
- Toolchains: flux 69aaadeb; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `spectral_norm/flux` | 968.5 ms | 8.07 ms | 959.7 ms | 975.5 ms | 17.9 MiB | 29.36 G | 76.81× |
| `spectral_norm/flux-native` | 12.6 ms | 0.39 ms | 12.1 ms | 13.9 ms | 1.8 MiB | 404.6 M | 1.00× |
| `spectral_norm/rust` | 1.85 ms | 0.07 ms | 1.73 ms | 2.02 ms | 1.6 MiB | 23.9 M | 0.15× |
| `spectral_norm/python` | 137.9 ms | 5.90 ms | 128.4 ms | 156.4 ms | 9.8 MiB | 3.61 G | 10.93× |
| `spectral_norm/haskell` | 16.0 ms | 0.41 ms | 14.5 ms | 17.0 ms | 11.1 MiB | 109.6 M | 1.27× |
| `spectral_norm/ocaml` | 5.91 ms | 0.71 ms | 5.11 ms | 8.40 ms | 4.6 MiB | 120.9 M | 0.47× |
| `spectral_norm/koka` | 5.46 ms | 0.60 ms | 4.65 ms | 7.46 ms | 2.6 MiB | 139.1 M | 0.43× |
| `spectral_norm/erlang` | 90.0 ms | 0.68 ms | 88.3 ms | 91.3 ms | 59.3 MiB | 1.87 G | 7.14× |
| `spectral_norm/elixir` | 154.9 ms | 1.33 ms | 152.1 ms | 157.5 ms | 65.9 MiB | 2.91 G | 12.29× |
| `spectral_norm/go` | 2.49 ms | 0.10 ms | 2.32 ms | 2.77 ms | 4.1 MiB | 40.8 M | 0.20× |

VM / native: 76.81×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 66 | – | – |
| `aether_dups` | 6 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 6546 | – | – |
| `compiler_allocs` | 1965044 | – | – |
| `core_size` | 725 | – | – |
| `vm_allocs` | 22526384 | – | – |
| `vm_instructions` | 70653225 | – | – |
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

- Generated: 2026-12-19 10:02 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 280 (smoke)
- Toolchains: flux 69aaadeb; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `mandelbrot/flux` | 1.064 s | 26.0 ms | 1.043 s | 1.093 s | 17.8 MiB | 28.08 G | 278.90× |
| `mandelbrot/flux-native` | 3.81 ms | 0.48 ms | 3.49 ms | 6.14 ms | 1.7 MiB | 38.2 M | 1.00× |
| `mandelbrot/rust` | 3.48 ms | 0.10 ms | 3.31 ms | 3.84 ms | 1.6 MiB | 36.5 M | 0.91× |
| `mandelbrot/python` | 153.4 ms | 3.11 ms | 147.9 ms | 160.7 ms | 9.5 MiB | 4.27 G | 40.22× |
| `mandelbrot/haskell` | 15.7 ms | 0.54 ms | 13.2 ms | 16.2 ms | 11.0 MiB | 100.0 M | 4.11× |
| `mandelbrot/ocaml` | 4.34 ms | 0.10 ms | 4.17 ms | 4.72 ms | 4.4 MiB | 65.6 M | 1.14× |
| `mandelbrot/koka` | 3.77 ms | 0.11 ms | 3.59 ms | 4.05 ms | 2.6 MiB | 52.7 M | 0.99× |
| `mandelbrot/erlang` | 104.9 ms | 2.51 ms | 102.0 ms | 112.3 ms | 59.2 MiB | 2.16 G | 27.50× |
| `mandelbrot/elixir` | 166.6 ms | 11.0 ms | 161.5 ms | 207.7 ms | 65.9 MiB | 3.08 G | 43.67× |
| `mandelbrot/go` | 4.01 ms | 0.16 ms | 3.69 ms | 4.49 ms | 4.0 MiB | 44.0 M | 1.05× |

VM / native: 278.90×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 46 | – | – |
| `aether_dups` | 2 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 6573 | – | – |
| `compiler_allocs` | 1969823 | – | – |
| `core_size` | 680 | – | – |
| `vm_allocs` | 4145790 | – | – |
| `vm_instructions` | 83913468 | – | – |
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

- Generated: 2026-12-19 10:02 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 40000 (smoke)
- Toolchains: flux 69aaadeb; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `fasta/flux` | 856.2 ms | 9.12 ms | 845.9 ms | 863.1 ms | 18.4 MiB | 24.70 G | 39.31× |
| `fasta/flux-native` | 21.8 ms | 0.22 ms | 21.4 ms | 22.4 ms | 1.7 MiB | 520.8 M | 1.00× |
| `fasta/rust` | 4.29 ms | 0.12 ms | 4.07 ms | 4.68 ms | 1.6 MiB | 30.1 M | 0.20× |
| `fasta/python` | 51.7 ms | 0.86 ms | 49.9 ms | 53.3 ms | 9.8 MiB | 1.23 G | 2.37× |
| `fasta/haskell` | 16.2 ms | 0.58 ms | 13.7 ms | 17.4 ms | 11.4 MiB | 141.4 M | 0.74× |
| `fasta/ocaml` | 8.32 ms | 0.19 ms | 7.89 ms | 8.86 ms | 4.3 MiB | 154.9 M | 0.38× |
| `fasta/koka` | 8.61 ms | 0.14 ms | 8.38 ms | 8.93 ms | 2.7 MiB | 140.1 M | 0.40× |
| `fasta/erlang` | 87.3 ms | 3.56 ms | 82.0 ms | 97.5 ms | 69.1 MiB | 1.66 G | 4.01× |
| `fasta/elixir` | 142.7 ms | 1.63 ms | 140.6 ms | 147.8 ms | 74.0 MiB | 2.56 G | 6.55× |
| `fasta/go` | 4.93 ms | 0.13 ms | 4.67 ms | 5.21 ms | 3.9 MiB | 36.9 M | 0.23× |

VM / native: 39.31×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 56 | – | – |
| `aether_dups` | 7 | – | – |
| `aether_reuses` | 1 | – | – |
| `bytecode_bytes` | 6940 | – | – |
| `compiler_allocs` | 1981162 | – | – |
| `core_size` | 549 | – | – |
| `vm_allocs` | 34624613 | – | – |
| `vm_instructions` | 50234645 | – | – |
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

- Generated: 2026-12-19 10:03 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 20000 (smoke)
- Toolchains: flux 69aaadeb; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `k_nucleotide/flux` | 1.795 s | 30.1 ms | 1.762 s | 1.820 s | 22.3 MiB | 50.08 G | 75.34× |
| `k_nucleotide/flux-native` | 23.8 ms | 2.02 ms | 22.7 ms | 35.9 ms | 4.6 MiB | 512.4 M | 1.00× |
| `k_nucleotide/rust` | 3.65 ms | 0.11 ms | 3.46 ms | 3.92 ms | 3.3 MiB | 63.7 M | 0.15× |
| `k_nucleotide/python` | 28.8 ms | 0.51 ms | 27.7 ms | 30.0 ms | 12.4 MiB | 568.9 M | 1.21× |
| `k_nucleotide/haskell` | 28.8 ms | 1.02 ms | 25.0 ms | 32.5 ms | 14.5 MiB | 324.3 M | 1.21× |
| `k_nucleotide/ocaml` | 11.5 ms | 0.13 ms | 11.4 ms | 12.0 ms | 8.2 MiB | 234.3 M | 0.48× |
| `k_nucleotide/koka` | 28.0 ms | 0.77 ms | 27.2 ms | 31.7 ms | 5.8 MiB | 704.6 M | 1.18× |
| `k_nucleotide/erlang` | 97.1 ms | 6.57 ms | 92.3 ms | 123.1 ms | 67.8 MiB | 1.87 G | 4.08× |
| `k_nucleotide/elixir` | 151.5 ms | 1.31 ms | 149.1 ms | 153.7 ms | 78.4 MiB | 2.77 G | 6.36× |
| `k_nucleotide/go` | 4.29 ms | 0.13 ms | 4.08 ms | 4.70 ms | 8.5 MiB | 69.2 M | 0.18× |

VM / native: 75.34×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 2 | – | – |
| `aether_drops` | 84 | – | – |
| `aether_dups` | 9 | – | – |
| `aether_reuses` | 2 | – | – |
| `bytecode_bytes` | 7415 | – | – |
| `compiler_allocs` | 2054315 | – | – |
| `core_size` | 792 | – | – |
| `vm_allocs` | 9816169 | – | – |
| `vm_instructions` | 9920230 | – | – |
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

- Generated: 2026-12-18 17:47 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `countdown/flux` | 1.298 s | 6.47 ms | 1.290 s | 1.302 s | 18.3 MiB | 35.35 G | 54.72× |
| `countdown/flux-direct` | 212.3 ms | 3.42 ms | 207.0 ms | 218.6 ms | 18.1 MiB | 6.10 G | 8.95× |
| `countdown/flux-native` | 23.7 ms | 0.78 ms | 21.5 ms | 25.4 ms | 1.9 MiB | 723.9 M | 1.00× |
| `countdown/flux-native-direct` | 1.18 ms | 0.06 ms | 1.08 ms | 1.38 ms | 2.0 MiB | 13.9 M | 0.05× |
| `countdown/rust` | 1.13 ms | 0.09 ms | 0.99 ms | 1.56 ms | 1.8 MiB | 12.6 M | 0.05× |
| `countdown/python` | 47.7 ms | 1.44 ms | 45.0 ms | 51.5 ms | 10.6 MiB | 1.27 G | 2.01× |
| `countdown/haskell` | 18.4 ms | 1.27 ms | 14.3 ms | 19.5 ms | 11.2 MiB | 52.4 M | 0.78× |
| `countdown/ocaml` | 46.5 ms | 0.36 ms | 45.6 ms | 47.2 ms | 4.7 MiB | 558.2 M | 1.96× |
| `countdown/koka` | 11.1 ms | 0.21 ms | 10.7 ms | 11.5 ms | 2.8 MiB | 352.6 M | 0.47× |
| `countdown/erlang` | 73.3 ms | 1.10 ms | 72.0 ms | 77.3 ms | 60.6 MiB | 1.52 G | 3.09× |
| `countdown/elixir` | 131.6 ms | 0.85 ms | 130.0 ms | 133.6 ms | 67.3 MiB | 2.42 G | 5.55× |
| `countdown/go` | 2.00 ms | 0.10 ms | 1.86 ms | 2.29 ms | 4.3 MiB | 20.5 M | 0.08× |

VM / native: 54.72×

Effect overhead (with handlers / direct style): VM 6.11×, native 20.07×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/countdown.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `countdown/flux` | 1.298 s | 1.268 s | 1.024× | 0.081 | within noise | 1.0082× |
| `countdown/flux-direct` | 212.3 ms | 241.6 ms | 0.879× | 0.000 | faster | 0.9348× |
| `countdown/flux-native` | 23.7 ms | 36.4 ms | 0.652× | 0.000 | faster | 0.6456× |
| `countdown/flux-native-direct` | 1.18 ms | 2.13 ms | 0.554× | 0.000 | faster | 0.5987× |
| `countdown/rust` | 1.13 ms | 1.14 ms | 0.988× | 0.091 | within noise | 0.9105× |
| `countdown/python` | 47.7 ms | 48.1 ms | 0.991× | 0.454 | within noise | 0.9997× |
| `countdown/haskell` | 18.4 ms | 17.1 ms | 1.078× | 0.000 | slower | 0.9771× |
| `countdown/ocaml` | 46.5 ms | 47.9 ms | 0.970× | 0.000 | faster | 0.9970× |
| `countdown/koka` | 11.1 ms | 11.0 ms | 1.010× | 0.010 | slower | 0.9963× |
| `countdown/erlang` | 73.3 ms | 78.5 ms | 0.934× | 0.000 | faster | 0.9628× |
| `countdown/elixir` | 131.6 ms | 153.0 ms | 0.860× | 0.000 | faster | 0.9581× |
| `countdown/go` | 2.00 ms | 2.06 ms | 0.973× | 0.002 | faster | 0.9389× |

Geomean of now / baseline: 0.895×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 38 | 38 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6120 | 6114 | +0.10% |
| `compiler_allocs` | 1900289 | 1982332 | -4.14% |
| `core_size` | 239 | 239 | +0.00% |
| `vm_allocs` | 48002993 | 48002990 | +0.00% |
| `vm_instructions` | 40001901 | 40001902 | -0.00% |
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

- Generated: 2026-12-18 17:48 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `iterator/flux` | 1.033 s | 20.5 ms | 1.010 s | 1.050 s | 18.3 MiB | 27.36 G | 83.19× |
| `iterator/flux-direct` | 268.3 ms | 3.55 ms | 262.4 ms | 273.1 ms | 18.2 MiB | 7.85 G | 21.60× |
| `iterator/flux-native` | 12.4 ms | 0.42 ms | 11.9 ms | 13.4 ms | 1.9 MiB | 391.9 M | 1.00× |
| `iterator/flux-native-direct` | 1.16 ms | 0.04 ms | 1.09 ms | 1.27 ms | 1.9 MiB | 13.9 M | 0.09× |
| `iterator/rust` | 1.32 ms | 0.05 ms | 1.25 ms | 1.47 ms | 1.8 MiB | 15.1 M | 0.11× |
| `iterator/python` | 75.1 ms | 1.74 ms | 70.8 ms | 78.3 ms | 10.6 MiB | 2.02 G | 6.05× |
| `iterator/haskell` | 18.5 ms | 1.16 ms | 14.2 ms | 19.3 ms | 11.2 MiB | 56.5 M | 1.49× |
| `iterator/ocaml` | 27.0 ms | 0.78 ms | 26.3 ms | 31.2 ms | 4.7 MiB | 312.1 M | 2.17× |
| `iterator/koka` | 8.67 ms | 0.12 ms | 8.48 ms | 8.97 ms | 2.8 MiB | 274.6 M | 0.70× |
| `iterator/erlang` | 75.3 ms | 2.47 ms | 72.8 ms | 86.8 ms | 60.6 MiB | 1.54 G | 6.06× |
| `iterator/elixir` | 131.6 ms | 1.11 ms | 129.3 ms | 133.3 ms | 67.3 MiB | 2.43 G | 10.60× |
| `iterator/go` | 2.01 ms | 0.11 ms | 1.83 ms | 2.28 ms | 4.3 MiB | 24.5 M | 0.16× |

VM / native: 83.19×

Effect overhead (with handlers / direct style): VM 3.85×, native 10.72×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/iterator.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `iterator/flux` | 1.033 s | 1.271 s | 0.813× | 0.081 | within noise | 0.7668× |
| `iterator/flux-direct` | 268.3 ms | 303.3 ms | 0.885× | 0.000 | faster | 0.9364× |
| `iterator/flux-native` | 12.4 ms | 19.3 ms | 0.644× | 0.000 | faster | 0.6606× |
| `iterator/flux-native-direct` | 1.16 ms | 1.81 ms | 0.640× | 0.000 | faster | 0.5511× |
| `iterator/rust` | 1.32 ms | 1.57 ms | 0.841× | 0.000 | faster | 0.9195× |
| `iterator/python` | 75.1 ms | 75.0 ms | 1.002× | 0.329 | within noise | 0.9991× |
| `iterator/haskell` | 18.5 ms | 16.6 ms | 1.116× | 0.000 | slower | 0.9790× |
| `iterator/ocaml` | 27.0 ms | 28.1 ms | 0.961× | 0.000 | faster | 0.9946× |
| `iterator/koka` | 8.67 ms | 8.87 ms | 0.977× | 0.000 | faster | 0.9951× |
| `iterator/erlang` | 75.3 ms | 80.2 ms | 0.939× | 0.000 | faster | 0.9683× |
| `iterator/elixir` | 131.6 ms | 156.0 ms | 0.844× | 0.000 | faster | 0.9519× |
| `iterator/go` | 2.01 ms | 2.16 ms | 0.930× | 0.000 | faster | 0.9478× |

Geomean of now / baseline: 0.872×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 38 | 38 | +0.00% |
| `aether_dups` | 3 | 3 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6144 | 6169 | -0.41% |
| `compiler_allocs` | 1903159 | 1985333 | -4.14% |
| `core_size` | 269 | 269 | +0.00% |
| `vm_allocs` | 32003027 | 52003060 | -38.46% |
| `vm_instructions` | 34001929 | 34001942 | -0.00% |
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

- Generated: 2026-12-18 17:48 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `counter/flux` | 1.345 s | 7.31 ms | 1.337 s | 1.352 s | 18.3 MiB | 37.19 G | 55.01× |
| `counter/flux-direct` | 261.5 ms | 2.63 ms | 257.6 ms | 265.0 ms | 18.2 MiB | 7.53 G | 10.70× |
| `counter/flux-native` | 24.4 ms | 0.82 ms | 22.7 ms | 26.8 ms | 1.9 MiB | 727.9 M | 1.00× |
| `counter/flux-native-direct` | 1.19 ms | 0.07 ms | 1.09 ms | 1.48 ms | 2.0 MiB | 13.9 M | 0.05× |
| `counter/rust` | 1.09 ms | 0.04 ms | 1.02 ms | 1.18 ms | 1.8 MiB | 12.6 M | 0.04× |
| `counter/python` | 72.0 ms | 1.69 ms | 68.0 ms | 77.4 ms | 10.6 MiB | 1.92 G | 2.95× |
| `counter/haskell` | 18.3 ms | 1.14 ms | 16.0 ms | 19.5 ms | 11.2 MiB | 54.5 M | 0.75× |
| `counter/ocaml` | 46.9 ms | 0.34 ms | 46.3 ms | 48.0 ms | 4.7 MiB | 562.2 M | 1.92× |
| `counter/koka` | 11.2 ms | 0.22 ms | 10.6 ms | 11.5 ms | 2.8 MiB | 360.6 M | 0.46× |
| `counter/erlang` | 73.8 ms | 0.85 ms | 72.4 ms | 75.4 ms | 60.5 MiB | 1.52 G | 3.02× |
| `counter/elixir` | 131.9 ms | 1.25 ms | 129.3 ms | 133.8 ms | 67.5 MiB | 2.42 G | 5.39× |
| `counter/go` | 2.00 ms | 0.09 ms | 1.86 ms | 2.25 ms | 4.3 MiB | 22.5 M | 0.08× |

VM / native: 55.01×

Effect overhead (with handlers / direct style): VM 5.14×, native 20.58×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/counter.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `counter/flux` | 1.345 s | 1.341 s | 1.003× | 0.663 | within noise | 1.0104× |
| `counter/flux-direct` | 261.5 ms | 292.6 ms | 0.894× | 0.000 | faster | 0.9546× |
| `counter/flux-native` | 24.4 ms | 36.9 ms | 0.663× | 0.000 | faster | 0.6469× |
| `counter/flux-native-direct` | 1.19 ms | 2.17 ms | 0.548× | 0.000 | faster | 0.5509× |
| `counter/rust` | 1.09 ms | 1.16 ms | 0.936× | 0.000 | faster | 0.9085× |
| `counter/python` | 72.0 ms | 72.1 ms | 0.998× | 0.775 | within noise | 0.9997× |
| `counter/haskell` | 18.3 ms | 16.8 ms | 1.088× | 0.000 | slower | 0.9787× |
| `counter/ocaml` | 46.9 ms | 47.0 ms | 0.998× | 0.125 | within noise | 0.9974× |
| `counter/koka` | 11.2 ms | 11.6 ms | 0.965× | 0.000 | faster | 0.9961× |
| `counter/erlang` | 73.8 ms | 79.9 ms | 0.925× | 0.000 | faster | 0.9581× |
| `counter/elixir` | 131.9 ms | 152.2 ms | 0.866× | 0.000 | faster | 0.9592× |
| `counter/go` | 2.00 ms | 2.08 ms | 0.961× | 0.000 | faster | 0.9435× |

Geomean of now / baseline: 0.890×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 38 | 38 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6133 | 6127 | +0.10% |
| `compiler_allocs` | 1901612 | 1983698 | -4.14% |
| `core_size` | 254 | 254 | +0.00% |
| `vm_allocs` | 48002996 | 48002993 | +0.00% |
| `vm_instructions` | 44001904 | 44001905 | -0.00% |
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

- Generated: 2026-12-18 17:48 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 17 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `generator/flux` | 310.6 ms | 1.92 ms | 308.3 ms | 313.4 ms | 18.5 MiB | 7.25 G | 31.27× |
| `generator/flux-direct` | 93.6 ms | 1.57 ms | 90.2 ms | 96.6 ms | 18.3 MiB | 1.90 G | 9.42× |
| `generator/flux-native` | 9.94 ms | 0.12 ms | 9.73 ms | 10.2 ms | 2.0 MiB | 259.2 M | 1.00× |
| `generator/flux-native-direct` | 1.28 ms | 0.04 ms | 1.20 ms | 1.39 ms | 1.9 MiB | 16.0 M | 0.13× |
| `generator/rust` | 1.20 ms | 0.03 ms | 1.14 ms | 1.27 ms | 1.8 MiB | 14.5 M | 0.12× |
| `generator/python` | 23.6 ms | 0.55 ms | 22.5 ms | 24.8 ms | 10.6 MiB | 422.7 M | 2.38× |
| `generator/haskell` | 19.1 ms | 0.41 ms | 17.2 ms | 19.5 ms | 11.3 MiB | 55.5 M | 1.92× |
| `generator/ocaml` | 4.92 ms | 0.38 ms | 4.61 ms | 6.27 ms | 4.7 MiB | 43.9 M | 0.49× |
| `generator/koka` | 14.2 ms | 0.31 ms | 13.6 ms | 14.9 ms | 2.9 MiB | 348.7 M | 1.43× |
| `generator/erlang` | 72.7 ms | 0.98 ms | 70.9 ms | 74.9 ms | 60.5 MiB | 1.49 G | 7.32× |
| `generator/elixir` | 127.8 ms | 1.63 ms | 126.3 ms | 131.4 ms | 67.2 MiB | 2.38 G | 12.87× |
| `generator/go` | 1.66 ms | 0.06 ms | 1.58 ms | 1.87 ms | 4.3 MiB | 20.2 M | 0.17× |

VM / native: 31.27×

Effect overhead (with handlers / direct style): VM 3.32×, native 7.77×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/generator.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `generator/flux` | 310.6 ms | 1.115 s | 0.279× | 0.016 | faster | 0.2374× |
| `generator/flux-direct` | 93.6 ms | 175.6 ms | 0.533× | 0.000 | faster | 0.4981× |
| `generator/flux-native` | 9.94 ms | 12.6 ms | 0.791× | 0.000 | faster | 0.8323× |
| `generator/flux-native-direct` | 1.28 ms | 1.68 ms | 0.762× | 0.000 | faster | 0.6153× |
| `generator/rust` | 1.20 ms | 1.28 ms | 0.940× | 0.000 | faster | 0.9186× |
| `generator/python` | 23.6 ms | 24.2 ms | 0.976× | 0.000 | faster | 0.9992× |
| `generator/haskell` | 19.1 ms | 16.9 ms | 1.127× | 0.000 | slower | 0.9749× |
| `generator/ocaml` | 4.92 ms | 4.93 ms | 0.998× | 0.565 | within noise | 0.9711× |
| `generator/koka` | 14.2 ms | 14.1 ms | 1.007× | 0.063 | within noise | 0.9962× |
| `generator/erlang` | 72.7 ms | 77.3 ms | 0.941× | 0.000 | faster | 0.9618× |
| `generator/elixir` | 127.8 ms | 150.8 ms | 0.848× | 0.000 | faster | 0.9535× |
| `generator/go` | 1.66 ms | 1.76 ms | 0.947× | 0.000 | faster | 0.9381× |

Geomean of now / baseline: 0.801×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 42 | 42 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6280 | 6405 | -1.95% |
| `compiler_allocs` | 1918748 | 2001620 | -4.14% |
| `core_size` | 311 | 311 | +0.00% |
| `vm_allocs` | 9792108 | 62367542 | -84.30% |
| `vm_instructions` | 5769289 | 11536447 | -49.99% |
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

- Generated: 2026-12-18 17:49 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `triples/flux` | 1.375 s | 3.43 ms | 1.373 s | 1.379 s | 18.4 MiB | 35.99 G | 13.58× |
| `triples/flux-direct` | 293.2 ms | 5.99 ms | 284.4 ms | 302.7 ms | 18.2 MiB | 8.63 G | 2.90× |
| `triples/flux-native` | 101.2 ms | 1.73 ms | 97.3 ms | 105.5 ms | 2.0 MiB | 2.64 G | 1.00× |
| `triples/flux-native-direct` | 1.69 ms | 0.07 ms | 1.61 ms | 1.97 ms | 2.0 MiB | 23.4 M | 0.02× |
| `triples/rust` | 1.58 ms | 0.05 ms | 1.51 ms | 1.70 ms | 1.8 MiB | 22.0 M | 0.02× |
| `triples/python` | 47.1 ms | 1.25 ms | 44.6 ms | 49.6 ms | 10.6 MiB | 1.20 G | 0.47× |
| `triples/haskell` | 18.8 ms | 0.79 ms | 15.4 ms | 19.4 ms | 11.3 MiB | 59.5 M | 0.19× |
| `triples/ocaml` | 2.18 ms | 0.22 ms | 1.95 ms | 2.87 ms | 2.5 MiB | 39.4 M | 0.02× |
| `triples/koka` | 205.1 ms | 0.94 ms | 203.7 ms | 206.6 ms | 2.9 MiB | 5.65 G | 2.03× |
| `triples/erlang` | 72.8 ms | 0.86 ms | 71.3 ms | 75.0 ms | 60.6 MiB | 1.54 G | 0.72× |
| `triples/elixir` | 128.5 ms | 1.19 ms | 126.5 ms | 130.9 ms | 67.4 MiB | 2.42 G | 1.27× |
| `triples/go` | 2.22 ms | 0.09 ms | 2.06 ms | 2.49 ms | 4.3 MiB | 36.6 M | 0.02× |

VM / native: 13.58×

Effect overhead (with handlers / direct style): VM 4.69×, native 59.95×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/triples.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `triples/flux` | 1.375 s | 1.418 s | 0.970× | 0.081 | within noise | 0.9802× |
| `triples/flux-direct` | 293.2 ms | 310.4 ms | 0.945× | 0.000 | faster | 1.0570× |
| `triples/flux-native` | 101.2 ms | 131.0 ms | 0.773× | 0.000 | faster | 0.7542× |
| `triples/flux-native-direct` | 1.69 ms | 1.68 ms | 1.003× | 0.469 | within noise | 0.9430× |
| `triples/rust` | 1.58 ms | 1.66 ms | 0.951× | 0.000 | faster | 0.9446× |
| `triples/python` | 47.1 ms | 47.1 ms | 1.000× | 0.953 | within noise | 0.9994× |
| `triples/haskell` | 18.8 ms | 16.3 ms | 1.151× | 0.000 | slower | 0.9799× |
| `triples/ocaml` | 2.18 ms | 2.25 ms | 0.969× | 0.019 | faster | 0.9683× |
| `triples/koka` | 205.1 ms | 203.7 ms | 1.007× | 0.002 | slower | 0.9996× |
| `triples/erlang` | 72.8 ms | 78.3 ms | 0.929× | 0.000 | faster | 0.9659× |
| `triples/elixir` | 128.5 ms | 153.3 ms | 0.838× | 0.000 | faster | 0.9560× |
| `triples/go` | 2.22 ms | 2.37 ms | 0.935× | 0.000 | faster | 0.9631× |

Geomean of now / baseline: 0.952×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 42 | 42 | +0.00% |
| `aether_dups` | 3 | 3 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6217 | 6215 | +0.03% |
| `compiler_allocs` | 1912919 | 1994852 | -4.11% |
| `core_size` | 344 | 344 | +0.00% |
| `vm_allocs` | 36041566 | 36041563 | +0.00% |
| `vm_instructions` | 46770285 | 50774017 | -7.89% |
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

- Generated: 2026-12-18 17:49 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 11 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `tree_explore/flux` | 765.7 ms | 3.41 ms | 762.9 ms | 769.5 ms | 19.1 MiB | 20.69 G | 132.62× |
| `tree_explore/flux-direct` | 529.8 ms | 2.42 ms | 525.8 ms | 532.2 ms | 19.0 MiB | 15.21 G | 91.76× |
| `tree_explore/flux-native` | 5.77 ms | 0.13 ms | 5.50 ms | 6.10 ms | 2.1 MiB | 127.6 M | 1.00× |
| `tree_explore/flux-native-direct` | 3.55 ms | 0.07 ms | 3.44 ms | 3.73 ms | 2.0 MiB | 57.3 M | 0.62× |
| `tree_explore/rust` | 1.91 ms | 0.06 ms | 1.81 ms | 2.06 ms | 2.1 MiB | 38.5 M | 0.33× |
| `tree_explore/python` | 41.1 ms | 0.49 ms | 39.9 ms | 42.1 ms | 11.0 MiB | 907.5 M | 7.13× |
| `tree_explore/haskell` | 18.4 ms | 1.03 ms | 13.7 ms | 19.0 ms | 11.2 MiB | 103.5 M | 3.19× |
| `tree_explore/ocaml` | 2.34 ms | 0.20 ms | 2.15 ms | 2.98 ms | 4.8 MiB | 41.7 M | 0.40× |
| `tree_explore/koka` | 4.99 ms | 0.10 ms | 4.84 ms | 5.44 ms | 3.0 MiB | 110.4 M | 0.86× |
| `tree_explore/erlang` | 74.1 ms | 1.07 ms | 71.8 ms | 76.7 ms | 60.6 MiB | 1.53 G | 12.83× |
| `tree_explore/elixir` | 132.7 ms | 1.09 ms | 131.2 ms | 134.9 ms | 67.4 MiB | 2.44 G | 22.98× |
| `tree_explore/go` | 2.06 ms | 0.10 ms | 1.92 ms | 2.37 ms | 6.3 MiB | 30.6 M | 0.36× |

VM / native: 132.62×

Effect overhead (with handlers / direct style): VM 1.45×, native 1.63×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/tree_explore.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `tree_explore/flux` | 765.7 ms | 980.1 ms | 0.781× | 0.081 | within noise | 0.7896× |
| `tree_explore/flux-direct` | 529.8 ms | 685.5 ms | 0.773× | 0.020 | faster | 0.7865× |
| `tree_explore/flux-native` | 5.77 ms | 6.81 ms | 0.847× | 0.000 | faster | 0.8135× |
| `tree_explore/flux-native-direct` | 3.55 ms | 3.63 ms | 0.980× | 0.000 | faster | 0.9480× |
| `tree_explore/rust` | 1.91 ms | 2.00 ms | 0.958× | 0.000 | faster | 0.9614× |
| `tree_explore/python` | 41.1 ms | 41.8 ms | 0.985× | 0.000 | faster | 0.9996× |
| `tree_explore/haskell` | 18.4 ms | 15.8 ms | 1.164× | 0.000 | slower | 0.9852× |
| `tree_explore/ocaml` | 2.34 ms | 2.35 ms | 0.995× | 0.040 | faster | 0.9698× |
| `tree_explore/koka` | 4.99 ms | 5.08 ms | 0.982× | 0.000 | faster | 0.9883× |
| `tree_explore/erlang` | 74.1 ms | 78.6 ms | 0.943× | 0.000 | faster | 0.9674× |
| `tree_explore/elixir` | 132.7 ms | 154.2 ms | 0.861× | 0.000 | faster | 0.9588× |
| `tree_explore/go` | 2.06 ms | 2.16 ms | 0.953× | 0.000 | faster | 0.9568× |

Geomean of now / baseline: 0.930×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 46 | 46 | +0.00% |
| `aether_dups` | 11 | 11 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6458 | 6555 | -1.48% |
| `compiler_allocs` | 1937697 | 2019853 | -4.07% |
| `core_size` | 437 | 437 | +0.00% |
| `vm_allocs` | 29684938 | 43250930 | -31.37% |
| `vm_instructions` | 28339077 | 33703217 | -15.92% |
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

- Generated: 2026-12-18 17:50 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 1500 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `parsing_dollars/flux` | 725.6 ms | 2.03 ms | 724.0 ms | 728.3 ms | 18.4 MiB | 21.65 G | 55.88× |
| `parsing_dollars/flux-direct` | 339.4 ms | 4.81 ms | 333.2 ms | 344.6 ms | 18.2 MiB | 9.84 G | 26.14× |
| `parsing_dollars/flux-native` | 13.0 ms | 0.28 ms | 12.4 ms | 13.7 ms | 2.0 MiB | 388.5 M | 1.00× |
| `parsing_dollars/flux-native-direct` | 1.17 ms | 0.04 ms | 1.11 ms | 1.26 ms | 1.9 MiB | 13.9 M | 0.09× |
| `parsing_dollars/rust` | 1.07 ms | 0.03 ms | 1.01 ms | 1.18 ms | 1.8 MiB | 12.5 M | 0.08× |
| `parsing_dollars/python` | 62.7 ms | 2.00 ms | 58.4 ms | 67.1 ms | 10.6 MiB | 1.58 G | 4.83× |
| `parsing_dollars/haskell` | 18.5 ms | 1.08 ms | 15.6 ms | 19.5 ms | 11.2 MiB | 53.2 M | 1.42× |
| `parsing_dollars/ocaml` | 15.9 ms | 0.48 ms | 15.5 ms | 18.6 ms | 4.7 MiB | 187.4 M | 1.23× |
| `parsing_dollars/koka` | 10.2 ms | 0.22 ms | 9.80 ms | 10.8 ms | 2.9 MiB | 309.1 M | 0.79× |
| `parsing_dollars/erlang` | 74.2 ms | 1.10 ms | 72.0 ms | 76.7 ms | 60.5 MiB | 1.53 G | 5.71× |
| `parsing_dollars/elixir` | 132.3 ms | 0.87 ms | 130.7 ms | 134.2 ms | 67.5 MiB | 2.43 G | 10.19× |
| `parsing_dollars/go` | 2.13 ms | 0.10 ms | 1.98 ms | 2.36 ms | 4.3 MiB | 33.5 M | 0.16× |

VM / native: 55.88×

Effect overhead (with handlers / direct style): VM 2.14×, native 11.08×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/parsing_dollars.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `parsing_dollars/flux` | 725.6 ms | 1.182 s | 0.614× | 0.052 | within noise | 0.6193× |
| `parsing_dollars/flux-direct` | 339.4 ms | 376.8 ms | 0.901× | 0.001 | faster | 0.8979× |
| `parsing_dollars/flux-native` | 13.0 ms | 15.8 ms | 0.820× | 0.000 | faster | 0.8000× |
| `parsing_dollars/flux-native-direct` | 1.17 ms | 2.85 ms | 0.411× | 0.000 | faster | 0.4197× |
| `parsing_dollars/rust` | 1.07 ms | 1.16 ms | 0.927× | 0.000 | faster | 0.9197× |
| `parsing_dollars/python` | 62.7 ms | 61.7 ms | 1.017× | 0.007 | slower | 1.0001× |
| `parsing_dollars/haskell` | 18.5 ms | 16.6 ms | 1.111× | 0.000 | slower | 0.9814× |
| `parsing_dollars/ocaml` | 15.9 ms | 16.4 ms | 0.974× | 0.000 | faster | 0.9940× |
| `parsing_dollars/koka` | 10.2 ms | 10.1 ms | 1.011× | 0.007 | slower | 0.9962× |
| `parsing_dollars/erlang` | 74.2 ms | 81.5 ms | 0.910× | 0.000 | faster | 0.9420× |
| `parsing_dollars/elixir` | 132.3 ms | 156.1 ms | 0.847× | 0.000 | faster | 0.9447× |
| `parsing_dollars/go` | 2.13 ms | 2.25 ms | 0.946× | 0.000 | faster | 0.9646× |

Geomean of now / baseline: 0.849×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 40 | 40 | +0.00% |
| `aether_dups` | 5 | 5 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6333 | 6415 | -1.28% |
| `compiler_allocs` | 1920025 | 2002364 | -4.11% |
| `core_size` | 358 | 358 | +0.00% |
| `vm_allocs` | 24825111 | 42909232 | -42.15% |
| `vm_instructions` | 42854003 | 42854036 | -0.00% |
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

- Generated: 2026-12-18 17:50 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 33 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `fibonacci_recursive/flux` | 1.093 s | 16.1 ms | 1.074 s | 1.103 s | 18.2 MiB | 33.09 G | 175.53× |
| `fibonacci_recursive/flux-native` | 6.23 ms | 0.17 ms | 5.86 ms | 6.61 ms | 1.9 MiB | 107.3 M | 1.00× |
| `fibonacci_recursive/rust` | 6.11 ms | 0.21 ms | 5.74 ms | 6.52 ms | 1.8 MiB | 111.7 M | 0.98× |
| `fibonacci_recursive/python` | 481.6 ms | 7.18 ms | 474.5 ms | 493.1 ms | 10.6 MiB | 13.90 G | 77.35× |
| `fibonacci_recursive/haskell` | 18.4 ms | 2.55 ms | 16.1 ms | 30.8 ms | 11.2 MiB | 250.9 M | 2.95× |
| `fibonacci_recursive/ocaml` | 9.98 ms | 0.60 ms | 9.29 ms | 11.6 ms | 2.5 MiB | 234.8 M | 1.60× |
| `fibonacci_recursive/koka` | 8.97 ms | 0.27 ms | 8.49 ms | 9.40 ms | 2.8 MiB | 273.9 M | 1.44× |
| `fibonacci_recursive/erlang` | 84.4 ms | 1.03 ms | 81.9 ms | 86.6 ms | 60.5 MiB | 1.83 G | 13.55× |
| `fibonacci_recursive/elixir` | 142.5 ms | 1.46 ms | 139.5 ms | 145.8 ms | 67.4 MiB | 2.72 G | 22.89× |
| `fibonacci_recursive/go` | 10.0 ms | 0.41 ms | 8.96 ms | 10.8 ms | 4.3 MiB | 206.6 M | 1.61× |

VM / native: 175.53×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/fibonacci_recursive.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `fibonacci_recursive/flux` | 1.093 s | 1.097 s | 0.997× | 0.663 | within noise | 1.0112× |
| `fibonacci_recursive/flux-native` | 6.23 ms | 13.9 ms | 0.448× | 0.000 | faster | 0.4994× |
| `fibonacci_recursive/rust` | 6.11 ms | 6.25 ms | 0.977× | 0.002 | faster | 0.9884× |
| `fibonacci_recursive/python` | 481.6 ms | 481.5 ms | 1.000× | 0.575 | within noise | 0.9998× |
| `fibonacci_recursive/haskell` | 18.4 ms | 23.3 ms | 0.791× | 0.191 | within noise | 0.9951× |
| `fibonacci_recursive/ocaml` | 9.98 ms | 10.4 ms | 0.957× | 0.000 | faster | 0.9944× |
| `fibonacci_recursive/koka` | 8.97 ms | 9.10 ms | 0.986× | 0.042 | faster | 0.9952× |
| `fibonacci_recursive/erlang` | 84.4 ms | 89.2 ms | 0.946× | 0.000 | faster | 0.9700× |
| `fibonacci_recursive/elixir` | 142.5 ms | 162.7 ms | 0.876× | 0.000 | faster | 0.9656× |
| `fibonacci_recursive/go` | 10.0 ms | 10.00 ms | 1.001× | 0.992 | within noise | 0.9935× |

Geomean of now / baseline: 0.877×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 36 | 38 | -5.26% |
| `aether_dups` | 1 | 1 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6091 | 6083 | +0.13% |
| `compiler_allocs` | 1897280 | 1979535 | -4.16% |
| `core_size` | 251 | 251 | +0.00% |
| `vm_allocs` | 2975 | 2972 | +0.10% |
| `vm_instructions` | 141741998 | 147444883 | -3.87% |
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

- Generated: 2026-12-18 17:50 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `product_early/flux` | 471.4 ms | 8.49 ms | 463.3 ms | 487.1 ms | 18.4 MiB | 14.69 G | 40.54× |
| `product_early/flux-direct` | 503.8 ms | 7.40 ms | 493.8 ms | 514.0 ms | 18.3 MiB | 15.92 G | 43.33× |
| `product_early/flux-native` | 11.6 ms | 0.22 ms | 11.1 ms | 12.3 ms | 2.0 MiB | 49.2 M | 1.00× |
| `product_early/flux-native-direct` | 2.62 ms | 0.05 ms | 2.51 ms | 2.73 ms | 2.0 MiB | 26.1 M | 0.23× |
| `product_early/rust` | 1.12 ms | 0.05 ms | 1.06 ms | 1.36 ms | 1.9 MiB | 13.0 M | 0.10× |
| `product_early/python` | 136.7 ms | 1.97 ms | 133.4 ms | 140.8 ms | 11.6 MiB | 2.86 G | 11.75× |
| `product_early/haskell` | 17.6 ms | 1.15 ms | 14.3 ms | 18.7 ms | 11.3 MiB | 136.7 M | 1.52× |
| `product_early/ocaml` | 5.62 ms | 0.15 ms | 5.37 ms | 6.06 ms | 44.5 MiB | 71.8 M | 0.48× |
| `product_early/koka` | 27.8 ms | 0.29 ms | 27.2 ms | 28.6 ms | 3.0 MiB | 435.5 M | 2.39× |
| `product_early/erlang` | 83.0 ms | 1.36 ms | 80.8 ms | 88.6 ms | 60.5 MiB | 1.56 G | 7.14× |
| `product_early/elixir` | 140.7 ms | 0.84 ms | 139.3 ms | 141.9 ms | 67.6 MiB | 2.46 G | 12.10× |
| `product_early/go` | 7.55 ms | 0.18 ms | 7.17 ms | 7.99 ms | 4.4 MiB | 43.9 M | 0.65× |

VM / native: 40.54×

Effect overhead (with handlers / direct style): VM 0.94×, native 4.44×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/product_early.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `product_early/flux` | 471.4 ms | 916.2 ms | 0.514× | 0.028 | faster | 0.5496× |
| `product_early/flux-direct` | 503.8 ms | 954.4 ms | 0.528× | 0.037 | faster | 0.5672× |
| `product_early/flux-native` | 11.6 ms | 31.6 ms | 0.368× | 0.000 | faster | 0.0787× |
| `product_early/flux-native-direct` | 2.62 ms | 2.70 ms | 0.968× | 0.000 | faster | 0.9522× |
| `product_early/rust` | 1.12 ms | 1.18 ms | 0.942× | 0.000 | faster | 0.9097× |
| `product_early/python` | 136.7 ms | 135.0 ms | 1.012× | 0.011 | slower | 0.9998× |
| `product_early/haskell` | 17.6 ms | 15.7 ms | 1.126× | 0.000 | slower | 0.9913× |
| `product_early/ocaml` | 5.62 ms | 5.87 ms | 0.957× | 0.000 | faster | 0.9814× |
| `product_early/koka` | 27.8 ms | 28.2 ms | 0.985× | 0.000 | faster | 0.9968× |
| `product_early/erlang` | 83.0 ms | 87.5 ms | 0.948× | 0.000 | faster | 0.9647× |
| `product_early/elixir` | 140.7 ms | 161.7 ms | 0.870× | 0.000 | faster | 0.9576× |
| `product_early/go` | 7.55 ms | 7.67 ms | 0.985× | 0.004 | faster | 0.9708× |

Geomean of now / baseline: 0.810×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 1 | 1 | +0.00% |
| `aether_drops` | 37 | 37 | +0.00% |
| `aether_dups` | 2 | 2 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6209 | 6225 | -0.26% |
| `compiler_allocs` | 1910236 | 1992133 | -4.11% |
| `core_size` | 310 | 310 | +0.00% |
| `vm_allocs` | 18059999 | 40071997 | -54.93% |
| `vm_instructions` | 38098913 | 62122915 | -38.67% |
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

- Generated: 2026-12-18 17:51 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 400 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `resume_nontail/flux` | 292.3 ms | 1.57 ms | 289.8 ms | 294.6 ms | 18.4 MiB | 7.91 G | 15.13× |
| `resume_nontail/flux-direct` | 138.6 ms | 2.45 ms | 135.3 ms | 146.5 ms | 18.2 MiB | 3.49 G | 7.17× |
| `resume_nontail/flux-native` | 19.3 ms | 0.32 ms | 18.6 ms | 20.1 ms | 2.1 MiB | 387.6 M | 1.00× |
| `resume_nontail/flux-native-direct` | 3.52 ms | 0.08 ms | 3.33 ms | 3.76 ms | 1.9 MiB | 30.7 M | 0.18× |
| `resume_nontail/rust` | 2.99 ms | 0.05 ms | 2.90 ms | 3.09 ms | 1.8 MiB | 23.4 M | 0.15× |
| `resume_nontail/python` | 62.6 ms | 0.71 ms | 61.2 ms | 64.1 ms | 10.9 MiB | 1.43 G | 3.24× |
| `resume_nontail/haskell` | 18.3 ms | 1.25 ms | 14.3 ms | 19.2 ms | 11.3 MiB | 61.3 M | 0.95× |
| `resume_nontail/ocaml` | 10.1 ms | 0.42 ms | 9.57 ms | 12.1 ms | 4.8 MiB | 90.6 M | 0.52× |
| `resume_nontail/koka` | 24.2 ms | 0.23 ms | 23.8 ms | 24.9 ms | 2.8 MiB | 595.7 M | 1.25× |
| `resume_nontail/erlang` | 75.0 ms | 1.07 ms | 72.2 ms | 77.0 ms | 60.5 MiB | 1.53 G | 3.88× |
| `resume_nontail/elixir` | 133.1 ms | 0.99 ms | 130.5 ms | 134.6 ms | 67.3 MiB | 2.42 G | 6.89× |
| `resume_nontail/go` | 3.65 ms | 0.14 ms | 3.35 ms | 3.90 ms | 4.3 MiB | 28.8 M | 0.19× |

VM / native: 15.13×

Effect overhead (with handlers / direct style): VM 2.11×, native 5.49×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/resume_nontail.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `resume_nontail/flux` | 292.3 ms | 486.6 ms | 0.601× | 0.001 | faster | 0.5950× |
| `resume_nontail/flux-direct` | 138.6 ms | 315.5 ms | 0.439× | 0.000 | faster | 0.4157× |
| `resume_nontail/flux-native` | 19.3 ms | 22.5 ms | 0.858× | 0.000 | faster | 0.8158× |
| `resume_nontail/flux-native-direct` | 3.52 ms | 3.78 ms | 0.929× | 0.000 | faster | 0.9463× |
| `resume_nontail/rust` | 2.99 ms | 3.07 ms | 0.975× | 0.000 | faster | 0.9473× |
| `resume_nontail/python` | 62.6 ms | 63.3 ms | 0.989× | 0.000 | faster | 0.9996× |
| `resume_nontail/haskell` | 18.3 ms | 15.9 ms | 1.155× | 0.000 | slower | 0.9804× |
| `resume_nontail/ocaml` | 10.1 ms | 10.1 ms | 0.998× | 0.285 | within noise | 0.9856× |
| `resume_nontail/koka` | 24.2 ms | 24.6 ms | 0.987× | 0.000 | faster | 0.9977× |
| `resume_nontail/erlang` | 75.0 ms | 79.9 ms | 0.939× | 0.000 | faster | 0.9633× |
| `resume_nontail/elixir` | 133.1 ms | 153.8 ms | 0.865× | 0.000 | faster | 0.9565× |
| `resume_nontail/go` | 3.65 ms | 3.73 ms | 0.977× | 0.004 | faster | 0.9563× |

Geomean of now / baseline: 0.868×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 39 | 39 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6179 | 6255 | -1.22% |
| `compiler_allocs` | 1908695 | 1991783 | -4.17% |
| `core_size` | 307 | 307 | +0.00% |
| `vm_allocs` | 9217000 | 16416997 | -43.86% |
| `vm_instructions` | 11226894 | 24830895 | -54.79% |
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

- Generated: 2026-12-18 17:51 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 10 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `nqueens_choice/flux` | 672.3 ms | 2.90 ms | 668.0 ms | 674.5 ms | 18.5 MiB | 18.46 G | 42.16× |
| `nqueens_choice/flux-direct` | 482.8 ms | 4.05 ms | 475.0 ms | 486.7 ms | 18.3 MiB | 14.28 G | 30.28× |
| `nqueens_choice/flux-native` | 15.9 ms | 0.26 ms | 15.2 ms | 16.5 ms | 2.0 MiB | 396.4 M | 1.00× |
| `nqueens_choice/flux-native-direct` | 3.48 ms | 0.07 ms | 3.36 ms | 3.65 ms | 2.0 MiB | 44.9 M | 0.22× |
| `nqueens_choice/rust` | 3.27 ms | 0.09 ms | 3.13 ms | 3.60 ms | 1.9 MiB | 41.0 M | 0.21× |
| `nqueens_choice/python` | 75.1 ms | 1.58 ms | 70.7 ms | 77.6 ms | 10.6 MiB | 1.88 G | 4.71× |
| `nqueens_choice/haskell` | 18.1 ms | 1.26 ms | 14.5 ms | 19.1 ms | 11.3 MiB | 101.4 M | 1.14× |
| `nqueens_choice/ocaml` | 3.79 ms | 0.22 ms | 3.57 ms | 4.49 ms | 3.3 MiB | 47.3 M | 0.24× |
| `nqueens_choice/koka` | 27.0 ms | 0.37 ms | 26.4 ms | 27.9 ms | 2.9 MiB | 715.2 M | 1.70× |
| `nqueens_choice/erlang` | 75.7 ms | 0.82 ms | 73.2 ms | 77.1 ms | 60.6 MiB | 1.55 G | 4.75× |
| `nqueens_choice/elixir` | 133.6 ms | 1.13 ms | 131.5 ms | 135.7 ms | 67.5 MiB | 2.44 G | 8.38× |
| `nqueens_choice/go` | 3.71 ms | 0.16 ms | 3.40 ms | 4.04 ms | 4.9 MiB | 37.9 M | 0.23× |

VM / native: 42.16×

Effect overhead (with handlers / direct style): VM 1.39×, native 4.58×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/nqueens_choice.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `nqueens_choice/flux` | 672.3 ms | 1.043 s | 0.645× | 0.052 | within noise | 0.6535× |
| `nqueens_choice/flux-direct` | 482.8 ms | 771.5 ms | 0.626× | 0.028 | faster | 0.6619× |
| `nqueens_choice/flux-native` | 15.9 ms | 18.5 ms | 0.861× | 0.000 | faster | 0.8572× |
| `nqueens_choice/flux-native-direct` | 3.48 ms | 3.57 ms | 0.975× | 0.002 | faster | 0.9986× |
| `nqueens_choice/rust` | 3.27 ms | 3.50 ms | 0.935× | 0.000 | faster | 0.9694× |
| `nqueens_choice/python` | 75.1 ms | 75.2 ms | 0.999× | 0.902 | within noise | 0.9996× |
| `nqueens_choice/haskell` | 18.1 ms | 16.2 ms | 1.119× | 0.000 | slower | 0.9880× |
| `nqueens_choice/ocaml` | 3.79 ms | 3.85 ms | 0.985× | 0.032 | faster | 0.9733× |
| `nqueens_choice/koka` | 27.0 ms | 27.0 ms | 1.000× | 0.992 | within noise | 0.9981× |
| `nqueens_choice/erlang` | 75.7 ms | 79.9 ms | 0.948× | 0.000 | faster | 0.9645× |
| `nqueens_choice/elixir` | 133.6 ms | 153.1 ms | 0.872× | 0.000 | faster | 0.9606× |
| `nqueens_choice/go` | 3.71 ms | 3.77 ms | 0.983× | 0.118 | within noise | 0.9654× |

Geomean of now / baseline: 0.900×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 1 | 1 | +0.00% |
| `aether_drops` | 42 | 42 | +0.00% |
| `aether_dups` | 5 | 5 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6292 | 6347 | -0.87% |
| `compiler_allocs` | 1921051 | 2003550 | -4.12% |
| `core_size` | 378 | 378 | +0.00% |
| `vm_allocs` | 18074806 | 35080227 | -48.48% |
| `vm_instructions` | 38665589 | 55187765 | -29.94% |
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

- Generated: 2026-12-18 17:52 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 6000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `handler_sieve/flux` | 751.7 ms | 17.0 ms | 736.6 ms | 774.4 ms | 18.8 MiB | 22.34 G | 25.35× |
| `handler_sieve/flux-direct` | 521.4 ms | 6.07 ms | 515.2 ms | 529.1 ms | 18.3 MiB | 16.22 G | 17.58× |
| `handler_sieve/flux-native` | 29.7 ms | 0.45 ms | 29.0 ms | 31.1 ms | 2.3 MiB | 321.2 M | 1.00× |
| `handler_sieve/flux-native-direct` | 3.00 ms | 0.07 ms | 2.91 ms | 3.17 ms | 2.0 MiB | 54.0 M | 0.10× |
| `handler_sieve/rust` | 2.19 ms | 0.06 ms | 2.08 ms | 2.32 ms | 1.9 MiB | 30.4 M | 0.07× |
| `handler_sieve/python` | 51.6 ms | 1.58 ms | 48.6 ms | 55.4 ms | 10.7 MiB | 1.30 G | 1.74× |
| `handler_sieve/haskell` | 18.2 ms | 1.17 ms | 14.2 ms | 19.0 ms | 11.3 MiB | 166.4 M | 0.61× |
| `handler_sieve/ocaml` | 50.2 ms | 0.49 ms | 48.7 ms | 51.3 ms | 5.5 MiB | 362.7 M | 1.69× |
| `handler_sieve/koka` | 29.3 ms | 0.40 ms | 28.8 ms | 31.3 ms | 3.1 MiB | 328.6 M | 0.99× |
| `handler_sieve/erlang` | 75.6 ms | 0.75 ms | 74.1 ms | 76.9 ms | 60.5 MiB | 1.58 G | 2.55× |
| `handler_sieve/elixir` | 133.4 ms | 0.98 ms | 131.0 ms | 134.9 ms | 67.3 MiB | 2.47 G | 4.50× |
| `handler_sieve/go` | 2.70 ms | 0.12 ms | 2.45 ms | 3.05 ms | 4.3 MiB | 32.5 M | 0.09× |

VM / native: 25.35×

Effect overhead (with handlers / direct style): VM 1.44×, native 9.88×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/handler_sieve.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `handler_sieve/flux` | 751.7 ms | 756.1 ms | 0.994× | 0.377 | within noise | 0.9861× |
| `handler_sieve/flux-direct` | 521.4 ms | 966.5 ms | 0.539× | 0.037 | faster | 0.5544× |
| `handler_sieve/flux-native` | 29.7 ms | 37.0 ms | 0.802× | 0.000 | faster | 0.6419× |
| `handler_sieve/flux-native-direct` | 3.00 ms | 3.04 ms | 0.985× | 0.006 | faster | 0.9390× |
| `handler_sieve/rust` | 2.19 ms | 2.30 ms | 0.952× | 0.000 | faster | 0.9593× |
| `handler_sieve/python` | 51.6 ms | 51.4 ms | 1.003× | 0.398 | within noise | 0.9997× |
| `handler_sieve/haskell` | 18.2 ms | 16.2 ms | 1.125× | 0.000 | slower | 0.9928× |
| `handler_sieve/ocaml` | 50.2 ms | 51.4 ms | 0.977× | 0.000 | faster | 0.9957× |
| `handler_sieve/koka` | 29.3 ms | 29.5 ms | 0.993× | 0.067 | within noise | 0.9959× |
| `handler_sieve/erlang` | 75.6 ms | 79.6 ms | 0.950× | 0.000 | faster | 0.9677× |
| `handler_sieve/elixir` | 133.4 ms | 159.1 ms | 0.838× | 0.000 | faster | 0.9612× |
| `handler_sieve/go` | 2.70 ms | 2.75 ms | 0.985× | 0.266 | within noise | 0.9593× |

Geomean of now / baseline: 0.915×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 46 | 46 | +0.00% |
| `aether_dups` | 3 | 3 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6172 | 6162 | +0.16% |
| `compiler_allocs` | 1906795 | 1988304 | -4.10% |
| `core_size` | 309 | 309 | +0.00% |
| `vm_allocs` | 20004013 | 20004010 | +0.00% |
| `vm_instructions` | 22278836 | 22278834 | +0.00% |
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

- Generated: 2026-12-18 17:52 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `mstate/flux` | 297.9 ms | 2.08 ms | 292.5 ms | 299.9 ms | 18.3 MiB | 7.24 G | 13.10× |
| `mstate/flux-direct` | 74.8 ms | 0.82 ms | 73.6 ms | 77.4 ms | 18.2 MiB | 1.46 G | 3.29× |
| `mstate/flux-native` | 22.7 ms | 0.37 ms | 22.1 ms | 23.8 ms | 89.2 MiB | 513.7 M | 1.00× |
| `mstate/flux-native-direct` | 1.18 ms | 0.06 ms | 1.10 ms | 1.36 ms | 2.0 MiB | 13.9 M | 0.05× |
| `mstate/rust` | 1.09 ms | 0.06 ms | 1.01 ms | 1.31 ms | 1.8 MiB | 12.6 M | 0.05× |
| `mstate/python` | 19.4 ms | 0.61 ms | 18.2 ms | 20.5 ms | 10.6 MiB | 337.7 M | 0.85× |
| `mstate/haskell` | 18.8 ms | 1.10 ms | 14.9 ms | 19.6 ms | 11.2 MiB | 47.2 M | 0.83× |
| `mstate/ocaml` | 11.2 ms | 0.48 ms | 10.8 ms | 13.7 ms | 4.7 MiB | 86.5 M | 0.49× |
| `mstate/koka` | 27.6 ms | 0.44 ms | 26.8 ms | 28.6 ms | 2.9 MiB | 800.3 M | 1.21× |
| `mstate/erlang` | 73.2 ms | 3.39 ms | 70.8 ms | 89.5 ms | 60.6 MiB | 1.49 G | 3.22× |
| `mstate/elixir` | 129.8 ms | 1.07 ms | 127.4 ms | 131.7 ms | 67.6 MiB | 2.39 G | 5.71× |
| `mstate/go` | 1.54 ms | 0.07 ms | 1.43 ms | 1.73 ms | 4.3 MiB | 16.9 M | 0.07× |

VM / native: 13.10×

Effect overhead (with handlers / direct style): VM 3.98×, native 19.22×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/mstate.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `mstate/flux` | 297.9 ms | 349.0 ms | 0.854× | 0.000 | faster | 0.8704× |
| `mstate/flux-direct` | 74.8 ms | 109.8 ms | 0.681× | 0.000 | faster | 0.7206× |
| `mstate/flux-native` | 22.7 ms | 28.2 ms | 0.806× | 0.000 | faster | 0.8180× |
| `mstate/flux-native-direct` | 1.18 ms | 1.35 ms | 0.874× | 0.000 | faster | 0.8570× |
| `mstate/rust` | 1.09 ms | 1.40 ms | 0.776× | 0.000 | faster | 0.9069× |
| `mstate/python` | 19.4 ms | 19.9 ms | 0.973× | 0.000 | faster | 0.9987× |
| `mstate/haskell` | 18.8 ms | 17.1 ms | 1.102× | 0.000 | slower | 0.9750× |
| `mstate/ocaml` | 11.2 ms | 11.3 ms | 0.997× | 0.770 | within noise | 0.9853× |
| `mstate/koka` | 27.6 ms | 27.6 ms | 1.002× | 0.493 | within noise | 0.9983× |
| `mstate/erlang` | 73.2 ms | 76.7 ms | 0.955× | 0.000 | faster | 0.9655× |
| `mstate/elixir` | 129.8 ms | 154.3 ms | 0.841× | 0.000 | faster | 0.9570× |
| `mstate/go` | 1.54 ms | 1.63 ms | 0.940× | 0.000 | faster | 0.9263× |

Geomean of now / baseline: 0.893×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 44 | 44 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6178 | 6174 | +0.06% |
| `compiler_allocs` | 1910620 | 1992658 | -4.12% |
| `core_size` | 271 | 271 | +0.00% |
| `vm_allocs` | 10003026 | 10003025 | +0.00% |
| `vm_instructions` | 7401922 | 7401923 | -0.00% |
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

- Generated: 2026-12-18 18:00 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 6 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_ack/flux` | 93.7 ms | 5.18 ms | 88.7 ms | 110.7 ms | 18.5 MiB | 2.03 G | 29.07× |
| `rec_ack/flux-direct` | 70.4 ms | 2.04 ms | 68.2 ms | 77.2 ms | 18.2 MiB | 1.34 G | 21.84× |
| `rec_ack/flux-native` | 3.23 ms | 0.10 ms | 3.03 ms | 3.55 ms | 2.0 MiB | 65.6 M | 1.00× |
| `rec_ack/flux-native-direct` | 1.54 ms | 0.04 ms | 1.44 ms | 1.67 ms | 2.0 MiB | 15.3 M | 0.48× |
| `rec_ack/rust` | 1.46 ms | 0.04 ms | 1.40 ms | 1.58 ms | 1.8 MiB | 13.9 M | 0.45× |
| `rec_ack/python` | 22.0 ms | 3.14 ms | 20.4 ms | 40.9 ms | 11.0 MiB | 373.4 M | 6.82× |
| `rec_ack/haskell` | 16.7 ms | 0.28 ms | 15.3 ms | 17.3 ms | 11.2 MiB | 48.4 M | 5.17× |
| `rec_ack/ocaml` | 3.86 ms | 0.37 ms | 3.47 ms | 4.99 ms | 5.0 MiB | 55.7 M | 1.20× |
| `rec_ack/koka` | 3.95 ms | 0.08 ms | 3.83 ms | 4.19 ms | 3.0 MiB | 66.5 M | 1.23× |
| `rec_ack/erlang` | 74.5 ms | 5.37 ms | 71.1 ms | 105.4 ms | 60.5 MiB | 1.50 G | 23.11× |
| `rec_ack/elixir` | 189.8 ms | 40.3 ms | 143.0 ms | 295.6 ms | 67.4 MiB | 2.50 G | 58.83× |
| `rec_ack/go` | 3.98 ms | 1.01 ms | 2.58 ms | 6.35 ms | 4.3 MiB | 20.1 M | 1.23× |

VM / native: 29.07×

Effect overhead (with handlers / direct style): VM 1.33×, native 2.09×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_ack.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_ack/flux` | 93.7 ms | 127.2 ms | 0.737× | 0.000 | faster | 0.7834× |
| `rec_ack/flux-direct` | 70.4 ms | 108.4 ms | 0.650× | 0.000 | faster | 0.6699× |
| `rec_ack/flux-native` | 3.23 ms | 4.07 ms | 0.793× | 0.000 | faster | 0.7992× |
| `rec_ack/flux-native-direct` | 1.54 ms | 1.65 ms | 0.933× | 0.000 | faster | 0.8935× |
| `rec_ack/rust` | 1.46 ms | 1.55 ms | 0.944× | 0.000 | faster | 0.9156× |
| `rec_ack/python` | 22.0 ms | 22.4 ms | 0.984× | 0.000 | faster | 0.9998× |
| `rec_ack/haskell` | 16.7 ms | 16.6 ms | 1.003× | 0.357 | within noise | 0.9757× |
| `rec_ack/ocaml` | 3.86 ms | 3.76 ms | 1.028× | 0.817 | within noise | 0.9777× |
| `rec_ack/koka` | 3.95 ms | 4.05 ms | 0.976× | 0.000 | faster | 0.9810× |
| `rec_ack/erlang` | 74.5 ms | 78.1 ms | 0.954× | 0.000 | faster | 0.9708× |
| `rec_ack/elixir` | 189.8 ms | 151.6 ms | 1.251× | 0.006 | slower | 1.0052× |
| `rec_ack/go` | 3.98 ms | 2.07 ms | 1.919× | 0.000 | slower | 0.9657× |

Geomean of now / baseline: 0.977×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 39 | 39 | +0.00% |
| `aether_dups` | 2 | 2 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6137 | 6127 | +0.16% |
| `compiler_allocs` | 1900854 | 1982558 | -4.12% |
| `core_size` | 274 | 274 | +0.00% |
| `vm_allocs` | 1463697 | 1463694 | +0.00% |
| `vm_instructions` | 3013188 | 3013186 | +0.00% |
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

- Generated: 2026-12-18 18:01 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 28 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_fib/flux` | 395.1 ms | 40.3 ms | 370.2 ms | 476.4 ms | 18.2 MiB | 10.79 G | 18.21× |
| `rec_fib/flux-direct` | 126.7 ms | 4.05 ms | 120.8 ms | 136.1 ms | 18.2 MiB | 3.00 G | 5.84× |
| `rec_fib/flux-native` | 21.7 ms | 1.60 ms | 19.2 ms | 26.3 ms | 2.0 MiB | 577.8 M | 1.00× |
| `rec_fib/flux-native-direct` | 1.97 ms | 0.24 ms | 1.68 ms | 2.96 ms | 1.9 MiB | 23.2 M | 0.09× |
| `rec_fib/rust` | 1.66 ms | 0.12 ms | 1.48 ms | 2.05 ms | 1.8 MiB | 22.0 M | 0.08× |
| `rec_fib/python` | 59.0 ms | 6.18 ms | 51.7 ms | 73.2 ms | 10.6 MiB | 1.24 G | 2.72× |
| `rec_fib/haskell` | 16.6 ms | 0.93 ms | 14.1 ms | 18.4 ms | 11.2 MiB | 64.8 M | 0.76× |
| `rec_fib/ocaml` | 9.62 ms | 0.52 ms | 9.25 ms | 12.6 ms | 4.7 MiB | 219.6 M | 0.44× |
| `rec_fib/koka` | 21.0 ms | 0.31 ms | 20.5 ms | 22.1 ms | 2.8 MiB | 603.6 M | 0.97× |
| `rec_fib/erlang` | 74.3 ms | 1.42 ms | 72.3 ms | 79.1 ms | 60.6 MiB | 1.52 G | 3.42× |
| `rec_fib/elixir` | 131.7 ms | 3.84 ms | 129.8 ms | 149.0 ms | 67.3 MiB | 2.41 G | 6.07× |
| `rec_fib/go` | 2.24 ms | 0.10 ms | 2.04 ms | 2.53 ms | 4.3 MiB | 32.6 M | 0.10× |

VM / native: 18.21×

Effect overhead (with handlers / direct style): VM 3.12×, native 10.99×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_fib.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_fib/flux` | 395.1 ms | 406.9 ms | 0.971× | 0.054 | within noise | 0.9635× |
| `rec_fib/flux-direct` | 126.7 ms | 164.9 ms | 0.768× | 0.000 | faster | 0.8169× |
| `rec_fib/flux-native` | 21.7 ms | 28.0 ms | 0.776× | 0.000 | faster | 0.7509× |
| `rec_fib/flux-native-direct` | 1.97 ms | 2.21 ms | 0.893× | 0.000 | faster | 0.7679× |
| `rec_fib/rust` | 1.66 ms | 1.66 ms | 0.996× | 0.303 | within noise | 0.9448× |
| `rec_fib/python` | 59.0 ms | 52.1 ms | 1.132× | 0.000 | slower | 1.0022× |
| `rec_fib/haskell` | 16.6 ms | 16.7 ms | 0.992× | 0.692 | within noise | 0.9834× |
| `rec_fib/ocaml` | 9.62 ms | 10.1 ms | 0.952× | 0.000 | faster | 0.9939× |
| `rec_fib/koka` | 21.0 ms | 21.3 ms | 0.989× | 0.000 | faster | 0.9978× |
| `rec_fib/erlang` | 74.3 ms | 78.3 ms | 0.949× | 0.000 | faster | 0.9677× |
| `rec_fib/elixir` | 131.7 ms | 151.8 ms | 0.868× | 0.000 | faster | 0.9585× |
| `rec_fib/go` | 2.24 ms | 2.29 ms | 0.979× | 0.036 | faster | 0.9617× |

Geomean of now / baseline: 0.934×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 42 | 42 | +0.00% |
| `aether_dups` | 1 | 1 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6132 | 6122 | +0.16% |
| `compiler_allocs` | 1901696 | 1983346 | -4.12% |
| `core_size` | 271 | 271 | +0.00% |
| `vm_allocs` | 15429815 | 15429812 | +0.00% |
| `vm_instructions` | 20056779 | 20056777 | +0.00% |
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

- Generated: 2026-12-18 18:01 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 25 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_tak/flux` | 549.6 ms | 8.50 ms | 541.1 ms | 560.3 ms | 18.2 MiB | 16.22 G | 17.20× |
| `rec_tak/flux-direct` | 210.5 ms | 17.9 ms | 188.1 ms | 248.1 ms | 18.3 MiB | 5.00 G | 6.59× |
| `rec_tak/flux-native` | 31.9 ms | 2.68 ms | 28.3 ms | 39.2 ms | 2.0 MiB | 882.5 M | 1.00× |
| `rec_tak/flux-native-direct` | 2.37 ms | 0.15 ms | 2.08 ms | 2.87 ms | 1.9 MiB | 41.8 M | 0.07× |
| `rec_tak/rust` | 2.24 ms | 0.31 ms | 2.00 ms | 3.59 ms | 1.8 MiB | 41.9 M | 0.07× |
| `rec_tak/python` | 89.8 ms | 6.36 ms | 82.7 ms | 106.1 ms | 10.6 MiB | 2.05 G | 2.81× |
| `rec_tak/haskell` | 16.2 ms | 0.74 ms | 13.8 ms | 17.5 ms | 11.3 MiB | 78.9 M | 0.51× |
| `rec_tak/ocaml` | 13.7 ms | 0.44 ms | 13.1 ms | 15.2 ms | 4.7 MiB | 304.9 M | 0.43× |
| `rec_tak/koka` | 28.9 ms | 0.36 ms | 28.4 ms | 29.9 ms | 2.8 MiB | 891.4 M | 0.91× |
| `rec_tak/erlang` | 75.4 ms | 2.13 ms | 72.3 ms | 84.6 ms | 60.5 MiB | 1.54 G | 2.36× |
| `rec_tak/elixir` | 132.5 ms | 1.29 ms | 129.5 ms | 134.5 ms | 67.6 MiB | 2.44 G | 4.15× |
| `rec_tak/go` | 3.02 ms | 0.12 ms | 2.65 ms | 3.33 ms | 4.3 MiB | 48.8 M | 0.09× |

VM / native: 17.20×

Effect overhead (with handlers / direct style): VM 2.61×, native 13.47×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_tak.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_tak/flux` | 549.6 ms | 576.9 ms | 0.953× | 0.012 | faster | 0.9829× |
| `rec_tak/flux-direct` | 210.5 ms | 261.1 ms | 0.806× | 0.000 | faster | 0.7499× |
| `rec_tak/flux-native` | 31.9 ms | 43.6 ms | 0.733× | 0.000 | faster | 0.7638× |
| `rec_tak/flux-native-direct` | 2.37 ms | 2.50 ms | 0.948× | 0.000 | faster | 0.8983× |
| `rec_tak/rust` | 2.24 ms | 2.17 ms | 1.031× | 0.844 | within noise | 0.9706× |
| `rec_tak/python` | 89.8 ms | 83.4 ms | 1.076× | 0.000 | slower | 1.0014× |
| `rec_tak/haskell` | 16.2 ms | 16.2 ms | 0.999× | 0.644 | within noise | 0.9871× |
| `rec_tak/ocaml` | 13.7 ms | 13.7 ms | 1.006× | 0.524 | within noise | 0.9958× |
| `rec_tak/koka` | 28.9 ms | 29.2 ms | 0.990× | 0.006 | faster | 0.9985× |
| `rec_tak/erlang` | 75.4 ms | 81.1 ms | 0.931× | 0.000 | faster | 0.9655× |
| `rec_tak/elixir` | 132.5 ms | 153.4 ms | 0.863× | 0.000 | faster | 0.9656× |
| `rec_tak/go` | 3.02 ms | 3.06 ms | 0.987× | 0.272 | within noise | 0.9741× |

Geomean of now / baseline: 0.939×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 46 | 46 | +0.00% |
| `aether_dups` | 7 | 7 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6201 | 6191 | +0.16% |
| `compiler_allocs` | 1906518 | 1988019 | -4.10% |
| `core_size` | 304 | 304 | +0.00% |
| `vm_allocs` | 21971997 | 21971994 | +0.00% |
| `vm_instructions` | 31786854 | 31786852 | +0.00% |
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

- Generated: 2026-12-18 18:01 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 16 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_motzkin/flux` | 463.7 ms | 1.43 ms | 461.4 ms | 465.8 ms | 18.4 MiB | 12.81 G | 24.74× |
| `rec_motzkin/flux-direct` | 244.3 ms | 1.57 ms | 242.1 ms | 246.8 ms | 18.3 MiB | 6.65 G | 13.04× |
| `rec_motzkin/flux-native` | 18.7 ms | 1.18 ms | 17.7 ms | 24.9 ms | 1.9 MiB | 546.3 M | 1.00× |
| `rec_motzkin/flux-native-direct` | 2.07 ms | 0.15 ms | 1.82 ms | 2.38 ms | 1.9 MiB | 30.1 M | 0.11× |
| `rec_motzkin/rust` | 1.75 ms | 0.09 ms | 1.58 ms | 1.92 ms | 1.8 MiB | 28.7 M | 0.09× |
| `rec_motzkin/python` | 86.5 ms | 2.57 ms | 83.8 ms | 95.8 ms | 10.6 MiB | 2.03 G | 4.62× |
| `rec_motzkin/haskell` | 16.0 ms | 0.58 ms | 13.9 ms | 16.6 ms | 11.3 MiB | 90.5 M | 0.85× |
| `rec_motzkin/ocaml` | 10.8 ms | 0.19 ms | 10.5 ms | 11.6 ms | 4.7 MiB | 232.7 M | 0.58× |
| `rec_motzkin/koka` | 22.7 ms | 0.16 ms | 22.2 ms | 23.2 ms | 2.8 MiB | 651.6 M | 1.21× |
| `rec_motzkin/erlang` | 75.5 ms | 1.03 ms | 73.7 ms | 78.6 ms | 60.5 MiB | 1.55 G | 4.03× |
| `rec_motzkin/elixir` | 134.8 ms | 3.99 ms | 130.9 ms | 149.8 ms | 67.5 MiB | 2.45 G | 7.19× |
| `rec_motzkin/go` | 2.78 ms | 0.11 ms | 2.57 ms | 3.00 ms | 4.3 MiB | 47.7 M | 0.15× |

VM / native: 24.74×

Effect overhead (with handlers / direct style): VM 1.90×, native 9.07×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_motzkin.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_motzkin/flux` | 463.7 ms | 498.8 ms | 0.929× | 0.008 | faster | 0.9579× |
| `rec_motzkin/flux-direct` | 244.3 ms | 284.9 ms | 0.858× | 0.000 | faster | 0.9084× |
| `rec_motzkin/flux-native` | 18.7 ms | 28.8 ms | 0.651× | 0.000 | faster | 0.7021× |
| `rec_motzkin/flux-native-direct` | 2.07 ms | 4.56 ms | 0.453× | 0.000 | faster | 0.2823× |
| `rec_motzkin/rust` | 1.75 ms | 1.85 ms | 0.946× | 0.000 | faster | 0.9570× |
| `rec_motzkin/python` | 86.5 ms | 86.0 ms | 1.006× | 0.698 | within noise | 0.9998× |
| `rec_motzkin/haskell` | 16.0 ms | 16.5 ms | 0.969× | 0.000 | faster | 0.9868× |
| `rec_motzkin/ocaml` | 10.8 ms | 10.9 ms | 0.992× | 0.003 | faster | 0.9945× |
| `rec_motzkin/koka` | 22.7 ms | 22.7 ms | 0.999× | 0.319 | within noise | 0.9980× |
| `rec_motzkin/erlang` | 75.5 ms | 78.7 ms | 0.960× | 0.000 | faster | 0.9698× |
| `rec_motzkin/elixir` | 134.8 ms | 152.3 ms | 0.885× | 0.000 | faster | 0.9630× |
| `rec_motzkin/go` | 2.78 ms | 2.84 ms | 0.977× | 0.014 | faster | 0.9736× |

Geomean of now / baseline: 0.866×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 48 | 48 | +0.00% |
| `aether_dups` | 2 | 2 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6246 | 6242 | +0.06% |
| `compiler_allocs` | 1917241 | 1998796 | -4.08% |
| `core_size` | 371 | 371 | +0.00% |
| `vm_allocs` | 17263865 | 17596790 | -1.89% |
| `vm_instructions` | 25367292 | 25952365 | -2.25% |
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

- Generated: 2026-12-18 18:02 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 30000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_sudan/flux` | 541.4 ms | 4.03 ms | 535.6 ms | 546.7 ms | 18.3 MiB | 16.61 G | 24.04× |
| `rec_sudan/flux-direct` | 296.6 ms | 6.62 ms | 290.0 ms | 311.5 ms | 18.2 MiB | 8.43 G | 13.17× |
| `rec_sudan/flux-native` | 22.5 ms | 0.30 ms | 21.8 ms | 23.1 ms | 1.9 MiB | 661.0 M | 1.00× |
| `rec_sudan/flux-native-direct` | 1.18 ms | 0.07 ms | 1.07 ms | 1.38 ms | 1.9 MiB | 13.9 M | 0.05× |
| `rec_sudan/rust` | 1.72 ms | 0.07 ms | 1.61 ms | 1.96 ms | 1.8 MiB | 32.5 M | 0.08× |
| `rec_sudan/python` | 119.3 ms | 1.69 ms | 115.4 ms | 122.0 ms | 10.6 MiB | 3.12 G | 5.30× |
| `rec_sudan/haskell` | 16.6 ms | 0.56 ms | 14.0 ms | 17.4 ms | 11.2 MiB | 76.1 M | 0.74× |
| `rec_sudan/ocaml` | 17.3 ms | 0.85 ms | 16.5 ms | 20.1 ms | 4.7 MiB | 237.4 M | 0.77× |
| `rec_sudan/koka` | 30.4 ms | 1.09 ms | 27.5 ms | 31.9 ms | 2.8 MiB | 644.4 M | 1.35× |
| `rec_sudan/erlang` | 76.1 ms | 0.99 ms | 74.6 ms | 78.2 ms | 60.5 MiB | 1.56 G | 3.38× |
| `rec_sudan/elixir` | 134.8 ms | 1.02 ms | 133.0 ms | 136.6 ms | 67.2 MiB | 2.46 G | 5.99× |
| `rec_sudan/go` | 3.13 ms | 0.12 ms | 2.88 ms | 3.44 ms | 4.3 MiB | 51.4 M | 0.14× |

VM / native: 24.04×

Effect overhead (with handlers / direct style): VM 1.83×, native 19.03×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_sudan.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_sudan/flux` | 541.4 ms | 571.9 ms | 0.947× | 0.012 | faster | 0.9903× |
| `rec_sudan/flux-direct` | 296.6 ms | 332.5 ms | 0.892× | 0.000 | faster | 0.9201× |
| `rec_sudan/flux-native` | 22.5 ms | 31.8 ms | 0.709× | 0.000 | faster | 0.7684× |
| `rec_sudan/flux-native-direct` | 1.18 ms | 2.30 ms | 0.515× | 0.000 | faster | 0.3278× |
| `rec_sudan/rust` | 1.72 ms | 1.77 ms | 0.969× | 0.000 | faster | 0.9625× |
| `rec_sudan/python` | 119.3 ms | 120.3 ms | 0.991× | 0.032 | faster | 1.0000× |
| `rec_sudan/haskell` | 16.6 ms | 16.4 ms | 1.010× | 0.139 | within noise | 0.9847× |
| `rec_sudan/ocaml` | 17.3 ms | 16.7 ms | 1.035× | 0.001 | slower | 0.9949× |
| `rec_sudan/koka` | 30.4 ms | 30.6 ms | 0.996× | 0.637 | within noise | 0.9981× |
| `rec_sudan/erlang` | 76.1 ms | 79.1 ms | 0.962× | 0.000 | faster | 0.9705× |
| `rec_sudan/elixir` | 134.8 ms | 154.6 ms | 0.872× | 0.000 | faster | 0.9661× |
| `rec_sudan/go` | 3.13 ms | 3.12 ms | 1.000× | 0.723 | within noise | 0.9759× |

Geomean of now / baseline: 0.893×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 41 | 41 | +0.00% |
| `aether_dups` | 3 | 3 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6174 | 6168 | +0.10% |
| `compiler_allocs` | 1905623 | 1987164 | -4.10% |
| `core_size` | 313 | 313 | +0.00% |
| `vm_allocs` | 17462981 | 17462978 | +0.00% |
| `vm_instructions` | 40531887 | 40531888 | -0.00% |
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

- Generated: 2026-12-18 18:02 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 10000 (smoke)
- Toolchains: flux ba78d9df; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_evenodd/flux` | 57.7 ms | 1.00 ms | 56.4 ms | 61.8 ms | 20.4 MiB | 915.5 M | 28.01× |
| `rec_evenodd/flux-direct` | 54.9 ms | 0.49 ms | 54.0 ms | 56.9 ms | 18.2 MiB | 848.4 M | 26.67× |
| `rec_evenodd/flux-native` | 2.06 ms | 0.49 ms | 1.47 ms | 3.59 ms | 2.8 MiB | 19.9 M | 1.00× |
| `rec_evenodd/flux-native-direct` | 1.29 ms | 0.13 ms | 1.13 ms | 1.70 ms | 1.9 MiB | 13.9 M | 0.63× |
| `rec_evenodd/rust` | 1.19 ms | 0.12 ms | 1.07 ms | 1.63 ms | 1.8 MiB | 12.6 M | 0.58× |
| `rec_evenodd/python` | 15.2 ms | 0.82 ms | 13.8 ms | 17.3 ms | 10.6 MiB | 175.0 M | 7.36× |
| `rec_evenodd/haskell` | 17.2 ms | 1.04 ms | 13.8 ms | 19.0 ms | 11.2 MiB | 46.5 M | 8.37× |
| `rec_evenodd/ocaml` | 2.17 ms | 0.32 ms | 1.75 ms | 3.03 ms | 6.0 MiB | 25.2 M | 1.05× |
| `rec_evenodd/koka` | 1.74 ms | 0.08 ms | 1.64 ms | 2.03 ms | 4.5 MiB | 21.4 M | 0.85× |
| `rec_evenodd/erlang` | 79.4 ms | 2.77 ms | 75.8 ms | 86.5 ms | 61.0 MiB | 1.57 G | 38.55× |
| `rec_evenodd/elixir` | 140.2 ms | 4.89 ms | 132.3 ms | 146.6 ms | 67.5 MiB | 2.40 G | 68.11× |
| `rec_evenodd/go` | 1.51 ms | 0.10 ms | 1.36 ms | 1.81 ms | 4.3 MiB | 16.5 M | 0.73× |

VM / native: 28.01×

Effect overhead (with handlers / direct style): VM 1.05×, native 1.59×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_evenodd.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_evenodd/flux` | 57.7 ms | 93.4 ms | 0.617× | 0.000 | faster | 0.6091× |
| `rec_evenodd/flux-direct` | 54.9 ms | 91.3 ms | 0.601× | 0.000 | faster | 0.5901× |
| `rec_evenodd/flux-native` | 2.06 ms | 1.65 ms | 1.250× | 0.000 | slower | 0.8641× |
| `rec_evenodd/flux-native-direct` | 1.29 ms | 1.52 ms | 0.851× | 0.002 | faster | 0.9124× |
| `rec_evenodd/rust` | 1.19 ms | 1.18 ms | 1.005× | 0.201 | within noise | 0.9066× |
| `rec_evenodd/python` | 15.2 ms | 14.7 ms | 1.034× | 0.003 | slower | 0.9989× |
| `rec_evenodd/haskell` | 17.2 ms | 17.3 ms | 0.996× | 0.953 | within noise | 0.9752× |
| `rec_evenodd/ocaml` | 2.17 ms | 2.10 ms | 1.030× | 0.151 | within noise | 0.9520× |
| `rec_evenodd/koka` | 1.74 ms | 1.82 ms | 0.961× | 0.000 | faster | 0.9432× |
| `rec_evenodd/erlang` | 79.4 ms | 80.7 ms | 0.983× | 0.004 | faster | 0.9674× |
| `rec_evenodd/elixir` | 140.2 ms | 151.3 ms | 0.927× | 0.000 | faster | 0.9645× |
| `rec_evenodd/go` | 1.51 ms | 1.57 ms | 0.964× | 0.000 | faster | 0.9275× |

Geomean of now / baseline: 0.917×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 39 | 39 | +0.00% |
| `aether_dups` | 2 | 2 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6132 | 6125 | +0.11% |
| `compiler_allocs` | 1903102 | 1985276 | -4.14% |
| `core_size` | 263 | 263 | +0.00% |
| `vm_allocs` | 153006 | 153003 | +0.00% |
| `vm_instructions` | 241902 | 241901 | +0.00% |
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

- Generated: 2026-12-19 11:40 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 300000 (smoke)
- Toolchains: flux 3485f881; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `ping_pong/flux` | 1.231 s | 6.33 ms | 1.226 s | 1.238 s | 19.7 MiB | 30.26 G | 2.38× |
| `ping_pong/flux-native` | 517.2 ms | 2.69 ms | 515.3 ms | 521.8 ms | 18.5 MiB | 10.60 G | 1.00× |
| `ping_pong/rust` | 879.5 ms | 38.7 ms | 856.8 ms | 924.2 ms | 1.6 MiB | 8.35 G | 1.70× |
| `ping_pong/python` | 8.941 s | 34.5 ms | 8.912 s | 8.979 s | 16.2 MiB | 43.73 G | 17.29× |
| `ping_pong/haskell` | 27.9 ms | 1.98 ms | 16.3 ms | 32.2 ms | 11.0 MiB | 453.0 M | 0.05× |
| `ping_pong/ocaml` | 36.0 ms | 0.23 ms | 35.5 ms | 36.4 ms | 4.7 MiB | 547.7 M | 0.07× |
| `ping_pong/erlang` | 534.1 ms | 2.20 ms | 531.6 ms | 536.2 ms | 48.2 MiB | 3.03 G | 1.03× |
| `ping_pong/elixir` | 581.6 ms | 4.34 ms | 575.6 ms | 586.5 ms | 55.5 MiB | 3.56 G | 1.12× |
| `ping_pong/go` | 39.4 ms | 0.73 ms | 37.5 ms | 41.8 ms | 4.2 MiB | 894.1 M | 0.08× |

VM / native: 2.38×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 54 | – | – |
| `aether_dups` | 6 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 6890 | – | – |
| `compiler_allocs` | 2188224 | – | – |
| `core_size` | 369 | – | – |
| `vm_allocs` | 34203492 | – | – |
| `vm_instructions` | 29402223 | – | – |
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

- Generated: 2026-12-19 11:41 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux 3485f881; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `chameneos/flux` | 989.1 ms | 5.81 ms | 982.4 ms | 992.6 ms | 20.4 MiB | 25.56 G | 2.78× |
| `chameneos/flux-native` | 355.4 ms | 3.38 ms | 352.9 ms | 363.5 ms | 18.7 MiB | 6.97 G | 1.00× |
| `chameneos/rust` | 793.4 ms | 4.23 ms | 790.3 ms | 798.2 ms | 2.0 MiB | 7.43 G | 2.23× |
| `chameneos/python` | 6.420 s | 11.4 ms | 6.408 s | 6.431 s | 16.5 MiB | 34.87 G | 18.06× |
| `chameneos/haskell` | 15.4 ms | 0.82 ms | 13.3 ms | 16.3 ms | 10.9 MiB | 251.4 M | 0.04× |
| `chameneos/ocaml` | 19.0 ms | 0.25 ms | 18.6 ms | 20.0 ms | 4.6 MiB | 279.4 M | 0.05× |
| `chameneos/erlang` | 280.0 ms | 2.60 ms | 273.9 ms | 283.4 ms | 48.2 MiB | 2.05 G | 0.79× |
| `chameneos/elixir` | 332.5 ms | 2.91 ms | 327.8 ms | 337.4 ms | 55.6 MiB | 2.59 G | 0.94× |
| `chameneos/go` | 27.9 ms | 0.51 ms | 26.8 ms | 28.7 ms | 4.2 MiB | 609.5 M | 0.08× |

VM / native: 2.78×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 91 | – | – |
| `aether_dups` | 13 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 7630 | – | – |
| `compiler_allocs` | 2286864 | – | – |
| `core_size` | 883 | – | – |
| `vm_allocs` | 28408026 | – | – |
| `vm_instructions` | 30507267 | – | – |
<!-- chameneos-report:end -->
