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

The benchmark suite is split into a smaller `core` set, a broader `extended` set, and an
`effects` set of programs written with effect handlers.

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
cargo xtask bench core             # or extended, effects, or all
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
samply record target/profiling/flux examples/io/aoc_day1.flx
```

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

- Generated: 2026-11-25 09:48 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 12 (smoke)
- Toolchains: flux 2c0d4ca3; hyperfine 2.0.0; rustc 1.100.0 (0ef1bc386 2026-11-09); Python 3.9.6; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `binarytrees/flux` | 454.2 ms | 1.79 ms | 450.6 ms | 455.1 ms | 21.0 MiB | 12.21 G | 134.27× |
| `binarytrees/flux-native` | 3.38 ms | 0.09 ms | 3.16 ms | 3.65 ms | 2.3 MiB | 66.3 M | 1.00× |
| `binarytrees/rust` | 17.9 ms | 1.59 ms | 16.0 ms | 24.4 ms | 2.5 MiB | 531.3 M | 5.30× |
| `binarytrees/python` | 95.7 ms | 1.10 ms | 93.8 ms | 98.7 ms | 10.6 MiB | 2.38 G | 28.29× |
| `binarytrees/erlang` | 76.6 ms | 0.81 ms | 74.8 ms | 78.1 ms | 76.6 MiB | 1.61 G | 22.65× |
| `binarytrees/elixir` | 135.2 ms | 2.78 ms | 131.9 ms | 142.5 ms | 83.1 MiB | 2.52 G | 39.98× |
| `binarytrees/go` | 7.25 ms | 0.21 ms | 6.85 ms | 8.13 ms | 10.1 MiB | 160.9 M | 2.14× |

VM / native: 134.27×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 50 | – | – |
| `aether_dups` | 6 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 6398 | – | – |
| `compiler_allocs` | 2032267 | – | – |
| `core_size` | 510 | – | – |
| `vm_allocs` | 12237161 | – | – |
| `vm_instructions` | 22720475 | – | – |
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

- Generated: 2026-11-25 09:49 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 16 (smoke)
- Toolchains: flux 2c0d4ca3; hyperfine 2.0.0; rustc 1.100.0 (0ef1bc386 2026-11-09); Python 3.9.6; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `cfold/flux` | 532.3 ms | 6.57 ms | 524.5 ms | 539.5 ms | 65.0 MiB | 14.30 G | 81.39× |
| `cfold/flux-native` | 6.54 ms | 0.13 ms | 6.26 ms | 6.94 ms | 11.6 MiB | 90.8 M | 1.00× |
| `cfold/rust` | 19.0 ms | 0.76 ms | 17.9 ms | 22.3 ms | 33.4 MiB | 436.9 M | 2.91× |
| `cfold/python` | 162.3 ms | 3.39 ms | 156.0 ms | 169.1 ms | 96.0 MiB | 3.50 G | 24.83× |
| `cfold/erlang` | 88.1 ms | 2.24 ms | 85.4 ms | 99.2 ms | 121.8 MiB | 1.78 G | 13.47× |
| `cfold/elixir` | 148.6 ms | 8.04 ms | 141.6 ms | 173.6 ms | 127.0 MiB | 2.69 G | 22.72× |
| `cfold/go` | 15.7 ms | 0.52 ms | 14.7 ms | 17.0 ms | 31.9 MiB | 519.2 M | 2.41× |

VM / native: 81.39×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 72 | – | – |
| `aether_dups` | 28 | – | – |
| `aether_reuses` | 10 | – | – |
| `bytecode_bytes` | 6985 | – | – |
| `compiler_allocs` | 2055643 | – | – |
| `core_size` | 584 | – | – |
| `vm_allocs` | 17968490 | – | – |
| `vm_instructions` | 21058862 | – | – |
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

- Generated: 2026-11-25 09:49 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 8 (smoke)
- Toolchains: flux 2c0d4ca3; hyperfine 2.0.0; rustc 1.100.0 (0ef1bc386 2026-11-09); Python 3.9.6; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `deriv/flux` | 1.202 s | 7.09 ms | 1.196 s | 1.210 s | 50.6 MiB | 30.99 G | 142.88× |
| `deriv/flux-native` | 8.41 ms | 0.16 ms | 8.05 ms | 8.76 ms | 12.6 MiB | 174.5 M | 1.00× |
| `deriv/rust` | 24.3 ms | 0.77 ms | 22.9 ms | 26.6 ms | 29.7 MiB | 573.5 M | 2.89× |
| `deriv/python` | 271.6 ms | 3.12 ms | 267.3 ms | 276.8 ms | 33.9 MiB | 5.70 G | 32.29× |
| `deriv/erlang` | 99.1 ms | 4.92 ms | 94.2 ms | 120.9 ms | 123.9 MiB | 1.84 G | 11.78× |
| `deriv/elixir` | 167.6 ms | 14.9 ms | 157.2 ms | 207.8 ms | 129.3 MiB | 2.77 G | 19.93× |
| `deriv/go` | 16.0 ms | 0.45 ms | 15.1 ms | 17.1 ms | 23.3 MiB | 579.6 M | 1.90× |

VM / native: 142.88×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 79 | – | – |
| `aether_dups` | 39 | – | – |
| `aether_reuses` | 18 | – | – |
| `bytecode_bytes` | 7904 | – | – |
| `compiler_allocs` | 2112369 | – | – |
| `core_size` | 922 | – | – |
| `vm_allocs` | 40518041 | – | – |
| `vm_instructions` | 49171565 | – | – |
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

- Generated: 2026-11-25 09:50 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 11 (smoke)
- Toolchains: flux 2c0d4ca3; hyperfine 2.0.0; rustc 1.100.0 (0ef1bc386 2026-11-09); Python 3.9.6; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `nqueens/flux` | 2.606 s | 11.9 ms | 2.592 s | 2.614 s | 19.1 MiB | 71.87 G | 182.35× |
| `nqueens/flux-native` | 14.3 ms | 0.24 ms | 13.6 ms | 14.7 ms | 2.1 MiB | 185.5 M | 1.00× |
| `nqueens/rust` | 13.8 ms | 1.62 ms | 13.2 ms | 22.5 ms | 2.0 MiB | 165.2 M | 0.97× |
| `nqueens/python` | 543.2 ms | 6.24 ms | 539.4 ms | 554.1 ms | 9.6 MiB | 14.60 G | 38.01× |
| `nqueens/erlang` | 94.0 ms | 0.83 ms | 92.4 ms | 95.4 ms | 75.7 MiB | 1.82 G | 6.58× |
| `nqueens/elixir` | 155.4 ms | 4.12 ms | 150.2 ms | 169.2 ms | 82.4 MiB | 2.72 G | 10.87× |
| `nqueens/go` | 13.1 ms | 0.38 ms | 12.8 ms | 15.6 ms | 4.5 MiB | 121.1 M | 0.92× |

VM / native: 182.35×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 43 | – | – |
| `aether_dups` | 6 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 6245 | – | – |
| `compiler_allocs` | 1997370 | – | – |
| `core_size` | 376 | – | – |
| `vm_allocs` | 50257371 | – | – |
| `vm_instructions` | 188827722 | – | – |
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

- Generated: 2026-12-10 11:54 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 48 (smoke)
- Toolchains: flux 7e513ad1; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `qsort/flux` | 504.1 ms | 4.79 ms | 498.1 ms | 511.4 ms | 19.6 MiB | 13.85 G | 108.13× |
| `qsort/flux-native` | 4.66 ms | 0.11 ms | 4.40 ms | 4.96 ms | 2.1 MiB | 96.6 M | 1.00× |
| `qsort/rust` | 1.48 ms | 0.06 ms | 1.38 ms | 1.74 ms | 2.1 MiB | 18.9 M | 0.32× |
| `qsort/python` | 38.2 ms | 0.52 ms | 37.3 ms | 39.9 ms | 10.2 MiB | 778.1 M | 8.20× |
| `qsort/haskell` | 16.6 ms | 0.61 ms | 14.4 ms | 17.2 ms | 11.5 MiB | 85.3 M | 3.56× |
| `qsort/ocaml` | 3.69 ms | 0.24 ms | 3.47 ms | 4.57 ms | 3.1 MiB | 72.2 M | 0.79× |
| `qsort/erlang` | 81.5 ms | 2.16 ms | 79.4 ms | 92.3 ms | 76.1 MiB | 1.58 G | 17.47× |
| `qsort/elixir` | 156.5 ms | 1.19 ms | 155.3 ms | 160.4 ms | 82.8 MiB | 2.50 G | 33.57× |
| `qsort/go` | 8.23 ms | 0.23 ms | 7.75 ms | 8.79 ms | 10.8 MiB | 134.8 M | 1.77× |

VM / native: 108.13×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/qsort.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `qsort/flux` | 504.1 ms | 771.4 ms | 0.654× | 0.037 | faster | 0.6702× |
| `qsort/flux-native` | 4.66 ms | 23.2 ms | 0.201× | 0.000 | faster | 0.1780× |
| `qsort/rust` | 1.48 ms | 1.55 ms | 0.950× | 0.000 | faster | 0.9987× |
| `qsort/python` | 38.2 ms | 40.2 ms | 0.951× | 0.000 | faster | 0.9965× |
| `qsort/erlang` | 81.5 ms | 80.0 ms | 1.018× | 0.000 | slower | 1.0128× |
| `qsort/elixir` | 156.5 ms | 140.2 ms | 1.116× | 0.000 | slower | 1.0184× |
| `qsort/go` | 8.23 ms | 7.82 ms | 1.053× | 0.000 | slower | 0.9960× |

Geomean of now / baseline: 0.757×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 62 | 66 | -6.06% |
| `aether_dups` | 4 | 6 | -33.33% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 7148 | 6871 | +4.03% |
| `compiler_allocs` | 2077919 | 2054042 | +1.16% |
| `core_size` | 824 | 727 | +13.34% |
| `vm_allocs` | 14616691 | 24707096 | -40.84% |
| `vm_instructions` | 22586336 | 32980006 | -31.52% |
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

- Generated: 2026-11-25 09:52 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux 2c0d4ca3; hyperfine 2.0.0; rustc 1.100.0 (0ef1bc386 2026-11-09); Python 3.9.6; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree_ck/flux` | 2.412 s | 23.8 ms | 2.397 s | 2.439 s | 27.5 MiB | 63.69 G | 180.30× |
| `rbtree_ck/flux-native` | 13.4 ms | 0.28 ms | 13.0 ms | 14.1 ms | 4.8 MiB | 352.0 M | 1.00× |
| `rbtree_ck/rust` | 30.1 ms | 0.76 ms | 28.2 ms | 32.3 ms | 8.9 MiB | 842.6 M | 2.25× |
| `rbtree_ck/python` | 235.8 ms | 2.21 ms | 232.2 ms | 240.2 ms | 15.4 MiB | 5.79 G | 17.63× |
| `rbtree_ck/erlang` | 83.9 ms | 0.95 ms | 82.3 ms | 87.0 ms | 84.9 MiB | 1.67 G | 6.27× |
| `rbtree_ck/elixir` | 144.1 ms | 3.16 ms | 138.2 ms | 153.8 ms | 91.0 MiB | 2.56 G | 10.77× |
| `rbtree_ck/go` | 23.3 ms | 0.49 ms | 22.5 ms | 24.9 ms | 12.1 MiB | 675.3 M | 1.74× |

VM / native: 180.30×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 64 | – | – |
| `aether_dups` | 45 | – | – |
| `aether_reuses` | 17 | – | – |
| `bytecode_bytes` | 7831 | – | – |
| `compiler_allocs` | 2079740 | – | – |
| `core_size` | 645 | – | – |
| `vm_allocs` | 81997993 | – | – |
| `vm_instructions` | 104410666 | – | – |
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

- Generated: 2026-11-25 09:52 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux 2c0d4ca3; hyperfine 2.0.0; rustc 1.100.0 (0ef1bc386 2026-11-09); Python 3.9.6; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree/flux` | 2.352 s | 17.3 ms | 2.335 s | 2.370 s | 27.4 MiB | 63.72 G | 175.43× |
| `rbtree/flux-native` | 13.4 ms | 0.80 ms | 12.7 ms | 16.9 ms | 4.8 MiB | 352.7 M | 1.00× |
| `rbtree/rust` | 34.7 ms | 1.46 ms | 29.9 ms | 37.5 ms | 8.9 MiB | 861.2 M | 2.59× |
| `rbtree/python` | 238.2 ms | 11.4 ms | 223.2 ms | 253.7 ms | 15.4 MiB | 5.58 G | 17.77× |
| `rbtree/erlang` | 97.5 ms | 10.8 ms | 86.2 ms | 127.7 ms | 85.0 MiB | 1.69 G | 7.27× |
| `rbtree/elixir` | 150.3 ms | 9.50 ms | 138.3 ms | 181.4 ms | 91.3 MiB | 2.57 G | 11.21× |
| `rbtree/go` | 22.1 ms | 0.43 ms | 21.3 ms | 24.0 ms | 12.0 MiB | 674.4 M | 1.65× |

VM / native: 175.43×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 65 | – | – |
| `aether_dups` | 45 | – | – |
| `aether_reuses` | 17 | – | – |
| `bytecode_bytes` | 7830 | – | – |
| `compiler_allocs` | 2080456 | – | – |
| `core_size` | 647 | – | – |
| `vm_allocs` | 81997993 | – | – |
| `vm_instructions` | 104460666 | – | – |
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

- Generated: 2026-11-25 09:52 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux 2c0d4ca3; hyperfine 2.0.0; rustc 1.100.0 (0ef1bc386 2026-11-09); Python 3.9.6; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree2/flux` | 2.365 s | 22.8 ms | 2.348 s | 2.391 s | 27.4 MiB | 63.71 G | 177.45× |
| `rbtree2/flux-native` | 13.3 ms | 0.24 ms | 12.9 ms | 14.1 ms | 4.8 MiB | 352.0 M | 1.00× |
| `rbtree2/rust` | 34.4 ms | 1.44 ms | 31.2 ms | 37.4 ms | 12.0 MiB | 880.0 M | 2.58× |
| `rbtree2/python` | 222.9 ms | 3.35 ms | 217.6 ms | 231.5 ms | 15.4 MiB | 5.57 G | 16.72× |
| `rbtree2/erlang` | 85.0 ms | 2.63 ms | 81.1 ms | 97.9 ms | 85.0 MiB | 1.67 G | 6.38× |
| `rbtree2/elixir` | 142.8 ms | 1.08 ms | 141.5 ms | 145.6 ms | 91.1 MiB | 2.55 G | 10.71× |
| `rbtree2/go` | 23.3 ms | 0.45 ms | 22.6 ms | 24.7 ms | 12.1 MiB | 673.6 M | 1.75× |

VM / native: 177.45×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 64 | – | – |
| `aether_dups` | 45 | – | – |
| `aether_reuses` | 17 | – | – |
| `bytecode_bytes` | 7836 | – | – |
| `compiler_allocs` | 2081052 | – | – |
| `core_size` | 653 | – | – |
| `vm_allocs` | 81997993 | – | – |
| `vm_instructions` | 104460666 | – | – |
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

- Generated: 2026-11-25 09:50 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux 2c0d4ca3; hyperfine 2.0.0; rustc 1.100.0 (0ef1bc386 2026-11-09); Python 3.9.6; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree_del/flux` | 2.464 s | 27.3 ms | 2.441 s | 2.494 s | 26.1 MiB | 64.75 G | 167.76× |
| `rbtree_del/flux-native` | 14.7 ms | 0.55 ms | 14.0 ms | 17.4 ms | 4.4 MiB | 354.1 M | 1.00× |
| `rbtree_del/rust` | 33.9 ms | 1.23 ms | 32.2 ms | 38.3 ms | 11.2 MiB | 891.8 M | 2.31× |
| `rbtree_del/python` | 224.6 ms | 2.00 ms | 221.1 ms | 227.7 ms | 14.4 MiB | 5.39 G | 15.29× |
| `rbtree_del/erlang` | 85.4 ms | 3.62 ms | 82.6 ms | 99.3 ms | 85.2 MiB | 1.67 G | 5.81× |
| `rbtree_del/elixir` | 142.4 ms | 0.84 ms | 140.5 ms | 143.6 ms | 91.3 MiB | 2.57 G | 9.69× |
| `rbtree_del/go` | 23.9 ms | 0.30 ms | 23.5 ms | 24.8 ms | 11.0 MiB | 685.0 M | 1.63× |

VM / native: 167.76×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 71 | – | – |
| `aether_dups` | 92 | – | – |
| `aether_reuses` | 18 | – | – |
| `bytecode_bytes` | 9570 | – | – |
| `compiler_allocs` | 2179534 | – | – |
| `core_size` | 1053 | – | – |
| `vm_allocs` | 83534581 | – | – |
| `vm_instructions` | 106005037 | – | – |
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

- Generated: 2026-11-25 09:51 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 20000 (smoke)
- Toolchains: flux 2c0d4ca3; hyperfine 2.0.0; rustc 1.100.0 (0ef1bc386 2026-11-09); Python 3.9.6; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `nbody/flux` | 1.847 s | 18.4 ms | 1.826 s | 1.859 s | 19.6 MiB | 51.17 G | 30.77× |
| `nbody/flux-native` | 60.0 ms | 1.27 ms | 57.8 ms | 63.6 ms | 2.1 MiB | 1.77 G | 1.00× |
| `nbody/rust` | 1.59 ms | 0.05 ms | 1.46 ms | 1.79 ms | 1.9 MiB | 19.2 M | 0.03× |
| `nbody/python` | 115.7 ms | 1.46 ms | 112.9 ms | 118.4 ms | 9.9 MiB | 2.85 G | 1.93× |
| `nbody/erlang` | 93.8 ms | 2.33 ms | 90.1 ms | 104.8 ms | 75.8 MiB | 1.85 G | 1.56× |
| `nbody/elixir` | 152.2 ms | 1.19 ms | 150.1 ms | 154.0 ms | 82.5 MiB | 2.75 G | 2.54× |
| `nbody/go` | 2.27 ms | 0.06 ms | 2.12 ms | 2.41 ms | 4.4 MiB | 33.4 M | 0.04× |

VM / native: 30.77×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 132 | – | – |
| `aether_dups` | 26 | – | – |
| `aether_reuses` | 3 | – | – |
| `bytecode_bytes` | 8106 | – | – |
| `compiler_allocs` | 2120545 | – | – |
| `core_size` | 864 | – | – |
| `vm_allocs` | 59045606 | – | – |
| `vm_instructions` | 100706154 | – | – |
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

- Generated: 2026-11-25 09:51 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 27 (smoke)
- Toolchains: flux 2c0d4ca3; hyperfine 2.0.0; rustc 1.100.0 (0ef1bc386 2026-11-09); Python 3.9.6; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `tak/flux` | 1.772 s | 13.0 ms | 1.758 s | 1.782 s | 19.1 MiB | 51.57 G | 164.00× |
| `tak/flux-native` | 10.8 ms | 0.24 ms | 10.4 ms | 11.2 ms | 2.1 MiB | 280.1 M | 1.00× |
| `tak/rust` | 9.62 ms | 0.07 ms | 9.44 ms | 9.80 ms | 2.0 MiB | 261.7 M | 0.89× |
| `tak/python` | 606.2 ms | 11.7 ms | 594.5 ms | 619.8 ms | 9.5 MiB | 16.13 G | 56.09× |
| `tak/erlang` | 94.3 ms | 5.51 ms | 89.9 ms | 120.1 ms | 75.9 MiB | 1.94 G | 8.72× |
| `tak/elixir` | 153.5 ms | 4.64 ms | 150.1 ms | 170.1 ms | 82.4 MiB | 2.83 G | 14.21× |
| `tak/go` | 12.2 ms | 0.74 ms | 11.4 ms | 13.7 ms | 4.4 MiB | 287.2 M | 1.13× |

VM / native: 164.00×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 36 | – | – |
| `aether_dups` | 2 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 6108 | – | – |
| `compiler_allocs` | 1985694 | – | – |
| `core_size` | 304 | – | – |
| `vm_allocs` | 31662351 | – | – |
| `vm_instructions` | 142469083 | – | – |
<!-- tak-report:end -->

## Wrapping Fibonacci

Koka's `sfib`: 20,000,000 turns of a loop over two 32-bit ints, restarting when
the second passes 10^9. The ints wrap on overflow. Rust, Go and Haskell use 32-bit
types; Flux, Python, OCaml, Erlang and Elixir mask the result to 32 bits, so every
port prints the same number.

On the VM, an Int past 2^45 is stored on the heap, and `x1 * x2` often gets there,
so the VM time includes those allocations.

The restart call passes literals to `x1` and `x2`. Both are read as Ints, so
both are owned and the call is a jump; before 17987628 they were borrowed,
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

- Generated: 2026-11-25 09:53 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 5000000 (smoke)
- Toolchains: flux 2c0d4ca3; hyperfine 2.0.0; rustc 1.100.0 (0ef1bc386 2026-11-09); Python 3.9.6; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `sfib/flux` | 2.414 s | 28.7 ms | 2.381 s | 2.435 s | 19.0 MiB | 68.83 G | 377.12× |
| `sfib/flux-native` | 6.40 ms | 0.13 ms | 6.22 ms | 6.90 ms | 2.1 MiB | 104.4 M | 1.00× |
| `sfib/rust` | 7.39 ms | 0.28 ms | 7.22 ms | 8.56 ms | 2.0 MiB | 53.6 M | 1.15× |
| `sfib/python` | 622.2 ms | 3.31 ms | 619.8 ms | 627.1 ms | 9.5 MiB | 17.22 G | 97.20× |
| `sfib/erlang` | 96.9 ms | 2.91 ms | 94.1 ms | 104.7 ms | 75.7 MiB | 1.97 G | 15.13× |
| `sfib/elixir` | 162.1 ms | 6.65 ms | 154.7 ms | 179.6 ms | 82.6 MiB | 2.89 G | 25.32× |
| `sfib/go` | 4.27 ms | 0.41 ms | 3.45 ms | 5.44 ms | 4.5 MiB | 78.2 M | 0.67× |

VM / native: 377.12×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 36 | – | – |
| `aether_dups` | 2 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 6149 | – | – |
| `compiler_allocs` | 1986671 | – | – |
| `core_size` | 307 | – | – |
| `vm_allocs` | 27780752 | – | – |
| `vm_instructions` | 211668574 | – | – |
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

- Generated: 2026-12-17 12:23 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 50000 (smoke)
- Toolchains: flux 55da2e46; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rbtree_poly/flux` | 1.618 s | 12.3 ms | 1.606 s | 1.630 s | 26.6 MiB | 47.55 G | 117.79× |
| `rbtree_poly/flux-native` | 13.7 ms | 0.27 ms | 13.2 ms | 14.4 ms | 4.5 MiB | 355.3 M | 1.00× |
| `rbtree_poly/rust` | 18.6 ms | 0.97 ms | 17.4 ms | 21.2 ms | 4.9 MiB | 527.3 M | 1.35× |
| `rbtree_poly/python` | 184.2 ms | 3.08 ms | 179.0 ms | 189.5 ms | 14.7 MiB | 4.61 G | 13.41× |
| `rbtree_poly/haskell` | 16.1 ms | 0.34 ms | 14.0 ms | 16.6 ms | 16.2 MiB | 202.9 M | 1.17× |
| `rbtree_poly/ocaml` | 7.16 ms | 0.20 ms | 6.83 ms | 7.71 ms | 6.9 MiB | 163.4 M | 0.52× |
| `rbtree_poly/koka` | 6.24 ms | 0.10 ms | 6.08 ms | 6.48 ms | 5.0 MiB | 98.1 M | 0.45× |
| `rbtree_poly/erlang` | 80.4 ms | 0.90 ms | 78.8 ms | 84.1 ms | 67.7 MiB | 1.65 G | 5.86× |
| `rbtree_poly/elixir` | 136.5 ms | 0.54 ms | 135.7 ms | 138.0 ms | 74.0 MiB | 2.54 G | 9.94× |
| `rbtree_poly/go` | 22.3 ms | 0.32 ms | 21.5 ms | 23.2 ms | 11.7 MiB | 677.9 M | 1.62× |

VM / native: 117.79×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rbtree_poly.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rbtree_poly/flux` | 1.618 s | 1.637 s | 0.988× | 0.190 | within noise | 0.9999× |
| `rbtree_poly/flux-native` | 13.7 ms | 13.8 ms | 0.995× | 0.482 | within noise | 0.9999× |
| `rbtree_poly/rust` | 18.6 ms | 18.7 ms | 0.994× | 0.584 | within noise | 0.9999× |
| `rbtree_poly/python` | 184.2 ms | 185.3 ms | 0.994× | 0.567 | within noise | 0.9998× |
| `rbtree_poly/haskell` | 16.1 ms | 16.4 ms | 0.978× | 0.000 | faster | 0.9991× |
| `rbtree_poly/ocaml` | 7.16 ms | 7.08 ms | 1.011× | 0.025 | slower | 0.9990× |
| `rbtree_poly/koka` | 6.24 ms | 6.36 ms | 0.981× | 0.549 | within noise | 1.0000× |
| `rbtree_poly/erlang` | 80.4 ms | 80.7 ms | 0.997× | 0.531 | within noise | 0.9976× |
| `rbtree_poly/elixir` | 136.5 ms | 135.8 ms | 1.005× | 0.026 | slower | 0.9979× |
| `rbtree_poly/go` | 22.3 ms | 22.4 ms | 0.994× | 0.180 | within noise | 0.9949× |

Geomean of now / baseline: 0.994×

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
| `compiler_allocs` | 2069628 | 2069732 | -0.01% |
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

The list is built through a function argument, which keeps its element type generic. With a
`List<Int>` the VM checks every element at every call
([KI-268](../docs/known_issues.md#ki-268)), and building the list would take time that
grows with the square of its length.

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

- Generated: 2026-12-17 12:23 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 3 (smoke)
- Toolchains: flux 55da2e46; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `lookup/flux` | 1.089 s | 5.93 ms | 1.083 s | 1.094 s | 63.9 MiB | 36.06 G | 112.51× |
| `lookup/flux-native` | 9.68 ms | 0.32 ms | 9.06 ms | 10.4 ms | 32.5 MiB | 138.6 M | 1.00× |
| `lookup/rust` | 7.83 ms | 0.32 ms | 7.52 ms | 9.48 ms | 17.1 MiB | 186.1 M | 0.81× |
| `lookup/python` | 264.2 ms | 8.28 ms | 252.9 ms | 279.6 ms | 102.0 MiB | 6.27 G | 27.30× |
| `lookup/haskell` | 29.0 ms | 0.71 ms | 26.9 ms | 29.8 ms | 55.1 MiB | 598.3 M | 3.00× |
| `lookup/ocaml` | 18.0 ms | 1.08 ms | 16.6 ms | 21.0 ms | 26.6 MiB | 480.4 M | 1.86× |
| `lookup/koka` | 9.66 ms | 0.23 ms | 9.35 ms | 10.3 ms | 25.7 MiB | 133.1 M | 1.00× |
| `lookup/erlang` | 94.4 ms | 2.59 ms | 91.8 ms | 101.4 ms | 116.9 MiB | 1.84 G | 9.75× |
| `lookup/elixir` | 159.9 ms | 7.02 ms | 153.4 ms | 173.8 ms | 122.5 MiB | 2.88 G | 16.52× |
| `lookup/go` | 19.0 ms | 1.16 ms | 17.3 ms | 21.3 ms | 21.4 MiB | 665.2 M | 1.96× |

VM / native: 112.51×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/lookup.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `lookup/flux` | 1.089 s | 1.124 s | 0.969× | 0.081 | within noise | 0.9996× |
| `lookup/flux-native` | 9.68 ms | 10.1 ms | 0.963× | 0.000 | faster | 0.9873× |
| `lookup/rust` | 7.83 ms | 8.83 ms | 0.887× | 0.000 | faster | 0.9947× |
| `lookup/python` | 264.2 ms | 260.5 ms | 1.014× | 0.325 | within noise | 1.0013× |
| `lookup/haskell` | 29.0 ms | 29.8 ms | 0.972× | 0.682 | within noise | 0.9964× |
| `lookup/ocaml` | 18.0 ms | 18.4 ms | 0.983× | 0.030 | faster | 0.9976× |
| `lookup/koka` | 9.66 ms | 9.94 ms | 0.972× | 0.000 | faster | 0.9871× |
| `lookup/erlang` | 94.4 ms | 92.9 ms | 1.016× | 0.003 | slower | 1.0006× |
| `lookup/elixir` | 159.9 ms | 155.6 ms | 1.028× | 0.038 | slower | 0.9987× |
| `lookup/go` | 19.0 ms | 18.9 ms | 1.005× | 0.524 | within noise | 1.0084× |

Geomean of now / baseline: 0.980×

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
| `compiler_allocs` | 1916543 | 1916717 | -0.01% |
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

- Generated: 2026-12-17 12:23 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 800 (smoke)
- Toolchains: flux 55da2e46; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `pyth/flux` | 701.0 ms | 12.4 ms | 687.9 ms | 713.5 ms | 18.2 MiB | 21.38 G | 361.95× |
| `pyth/flux-native` | 1.94 ms | 0.21 ms | 1.64 ms | 2.45 ms | 1.9 MiB | 25.0 M | 1.00× |
| `pyth/rust` | 1.58 ms | 0.08 ms | 1.43 ms | 1.77 ms | 1.7 MiB | 23.6 M | 0.82× |
| `pyth/python` | 144.3 ms | 3.64 ms | 135.8 ms | 151.4 ms | 9.1 MiB | 4.23 G | 74.51× |
| `pyth/haskell` | 15.9 ms | 0.71 ms | 13.8 ms | 17.0 ms | 11.2 MiB | 157.3 M | 8.21× |
| `pyth/ocaml` | 3.98 ms | 0.19 ms | 3.74 ms | 4.75 ms | 4.6 MiB | 100.8 M | 2.05× |
| `pyth/koka` | 4.27 ms | 0.12 ms | 4.10 ms | 4.75 ms | 2.7 MiB | 86.4 M | 2.21× |
| `pyth/erlang` | 82.4 ms | 5.00 ms | 77.5 ms | 94.5 ms | 58.5 MiB | 1.67 G | 42.53× |
| `pyth/elixir` | 137.6 ms | 2.20 ms | 135.1 ms | 145.3 ms | 65.1 MiB | 2.56 G | 71.04× |
| `pyth/go` | 3.39 ms | 0.30 ms | 2.90 ms | 3.99 ms | 4.2 MiB | 56.2 M | 1.75× |

VM / native: 361.95×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/pyth.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `pyth/flux` | 701.0 ms | 752.9 ms | 0.931× | 0.112 | within noise | 0.9988× |
| `pyth/flux-native` | 1.94 ms | 1.69 ms | 1.149× | 0.000 | slower | 1.0016× |
| `pyth/rust` | 1.58 ms | 1.58 ms | 0.998× | 0.426 | within noise | 1.0003× |
| `pyth/python` | 144.3 ms | 167.0 ms | 0.864× | 0.000 | faster | 0.9971× |
| `pyth/haskell` | 15.9 ms | 16.3 ms | 0.975× | 0.060 | within noise | 0.9993× |
| `pyth/ocaml` | 3.98 ms | 4.04 ms | 0.985× | 0.066 | within noise | 1.0000× |
| `pyth/koka` | 4.27 ms | 4.25 ms | 1.006× | 0.546 | within noise | 1.0000× |
| `pyth/erlang` | 82.4 ms | 78.8 ms | 1.045× | 0.000 | slower | 1.0002× |
| `pyth/elixir` | 137.6 ms | 136.6 ms | 1.007× | 0.006 | slower | 0.9983× |
| `pyth/go` | 3.39 ms | 3.14 ms | 1.081× | 0.000 | slower | 1.0005× |

Geomean of now / baseline: 1.001×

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
| `compiler_allocs` | 1928672 | 1928836 | -0.01% |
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

- Generated: 2026-12-17 12:24 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 20 (smoke)
- Toolchains: flux 55da2e46; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.5 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `hamming/flux` | 935.0 ms | 10.2 ms | 924.8 ms | 945.3 ms | 22.2 MiB | 29.02 G | 52.04× |
| `hamming/flux-native` | 18.0 ms | 1.86 ms | 16.8 ms | 27.9 ms | 2.6 MiB | 171.1 M | 1.00× |
| `hamming/rust` | 36.3 ms | 0.58 ms | 35.4 ms | 37.8 ms | 3.3 MiB | 611.7 M | 2.02× |
| `hamming/python` | 171.5 ms | 3.48 ms | 165.0 ms | 176.5 ms | 10.0 MiB | 4.85 G | 9.54× |
| `hamming/haskell` | 16.0 ms | 0.42 ms | 14.0 ms | 16.3 ms | 13.1 MiB | 143.5 M | 0.89× |
| `hamming/ocaml` | 12.4 ms | 0.17 ms | 12.1 ms | 13.0 ms | 6.0 MiB | 98.6 M | 0.69× |
| `hamming/koka` | 7.29 ms | 0.80 ms | 6.50 ms | 10.4 ms | 3.0 MiB | 124.6 M | 0.41× |
| `hamming/erlang` | 87.5 ms | 1.19 ms | 84.2 ms | 90.1 ms | 61.9 MiB | 1.64 G | 4.87× |
| `hamming/elixir` | 145.3 ms | 0.98 ms | 143.1 ms | 147.4 ms | 69.0 MiB | 2.54 G | 8.09× |
| `hamming/go` | 22.8 ms | 0.36 ms | 22.0 ms | 23.5 ms | 12.1 MiB | 436.1 M | 1.27× |

VM / native: 52.04×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/hamming.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `hamming/flux` | 935.0 ms | 961.6 ms | 0.972× | 0.081 | within noise | 1.0000× |
| `hamming/flux-native` | 18.0 ms | 17.0 ms | 1.060× | 0.000 | slower | 1.0002× |
| `hamming/rust` | 36.3 ms | 36.4 ms | 0.998× | 0.422 | within noise | 0.9998× |
| `hamming/python` | 171.5 ms | 174.6 ms | 0.982× | 0.145 | within noise | 1.0020× |
| `hamming/haskell` | 16.0 ms | 15.7 ms | 1.019× | 0.000 | slower | 1.0009× |
| `hamming/ocaml` | 12.4 ms | 12.4 ms | 1.006× | 0.044 | slower | 1.0013× |
| `hamming/koka` | 7.29 ms | 6.71 ms | 1.086× | 0.000 | slower | 1.0004× |
| `hamming/erlang` | 87.5 ms | 87.2 ms | 1.004× | 0.053 | within noise | 1.0009× |
| `hamming/elixir` | 145.3 ms | 149.7 ms | 0.971× | 0.024 | faster | 0.9975× |
| `hamming/go` | 22.8 ms | 23.7 ms | 0.964× | 0.000 | faster | 1.0044× |

Geomean of now / baseline: 1.005×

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
| `compiler_allocs` | 1927029 | 1927030 | -0.00% |
| `core_size` | 388 | 388 | +0.00% |
| `vm_allocs` | 48100752 | 48100752 | +0.00% |
| `vm_instructions` | 57276395 | 57276395 | +0.00% |
<!-- hamming-report:end -->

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

- Generated: 2026-12-05 18:00 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000000 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `countdown/flux` | 1.268 s | 10.2 ms | 1.261 s | 1.280 s | 18.8 MiB | 35.06 G | 34.84× |
| `countdown/flux-direct` | 241.6 ms | 2.61 ms | 238.0 ms | 246.9 ms | 18.7 MiB | 6.53 G | 6.64× |
| `countdown/flux-native` | 36.4 ms | 0.44 ms | 34.9 ms | 37.5 ms | 2.1 MiB | 1.12 G | 1.00× |
| `countdown/flux-native-direct` | 2.13 ms | 0.07 ms | 2.04 ms | 2.32 ms | 2.1 MiB | 23.2 M | 0.06× |
| `countdown/rust` | 1.14 ms | 0.06 ms | 1.07 ms | 1.41 ms | 2.0 MiB | 13.9 M | 0.03× |
| `countdown/python` | 48.1 ms | 1.96 ms | 44.4 ms | 55.6 ms | 10.2 MiB | 1.27 G | 1.32× |
| `countdown/haskell` | 17.1 ms | 0.81 ms | 15.4 ms | 19.0 ms | 11.4 MiB | 53.7 M | 0.47× |
| `countdown/ocaml` | 47.9 ms | 1.89 ms | 45.8 ms | 53.8 ms | 4.8 MiB | 559.9 M | 1.32× |
| `countdown/koka` | 11.0 ms | 0.24 ms | 10.5 ms | 11.5 ms | 3.0 MiB | 354.0 M | 0.30× |
| `countdown/erlang` | 78.5 ms | 2.88 ms | 75.9 ms | 92.9 ms | 61.1 MiB | 1.58 G | 2.16× |
| `countdown/elixir` | 153.0 ms | 5.12 ms | 148.9 ms | 169.4 ms | 67.7 MiB | 2.52 G | 4.20× |
| `countdown/go` | 2.06 ms | 0.09 ms | 1.93 ms | 2.26 ms | 4.4 MiB | 21.9 M | 0.06× |

VM / native: 34.84×

Effect overhead (with handlers / direct style): VM 5.25×, native 17.08×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/countdown.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `countdown/flux` | 1.268 s | 1.276 s | 0.994× | 0.383 | within noise | 0.9998× |
| `countdown/flux-direct` | 241.6 ms | 247.1 ms | 0.978× | 0.010 | faster | 0.9996× |
| `countdown/flux-native` | 36.4 ms | 37.7 ms | 0.966× | 0.000 | faster | 0.9996× |
| `countdown/flux-native-direct` | 2.13 ms | 2.60 ms | 0.820× | 0.000 | faster | 0.9979× |
| `countdown/rust` | 1.14 ms | 1.47 ms | 0.775× | 0.000 | faster | 0.9993× |
| `countdown/python` | 48.1 ms | 48.1 ms | 1.001× | 0.807 | within noise | 1.0000× |
| `countdown/haskell` | 17.1 ms | 16.6 ms | 1.027× | 0.095 | within noise | 0.9992× |
| `countdown/ocaml` | 47.9 ms | 48.5 ms | 0.989× | 0.058 | within noise | 0.9997× |
| `countdown/erlang` | 78.5 ms | 79.7 ms | 0.984× | 0.046 | faster | 0.9989× |
| `countdown/elixir` | 153.0 ms | 151.6 ms | 1.010× | 0.726 | within noise | 1.0023× |
| `countdown/go` | 2.06 ms | 2.09 ms | 0.983× | 0.040 | faster | 0.9993× |

Geomean of now / baseline: 0.954×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 38 | 38 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6114 | 6114 | +0.00% |
| `compiler_allocs` | 1982332 | 1982366 | -0.00% |
| `core_size` | 239 | 239 | +0.00% |
| `vm_allocs` | 48002990 | 48002990 | +0.00% |
| `vm_instructions` | 40001902 | 40001902 | +0.00% |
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

- Generated: 2026-12-05 18:00 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000000 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `iterator/flux` | 1.271 s | 29.4 ms | 1.249 s | 1.304 s | 18.8 MiB | 35.68 G | 65.91× |
| `iterator/flux-direct` | 303.3 ms | 5.57 ms | 291.7 ms | 314.2 ms | 18.7 MiB | 8.38 G | 15.73× |
| `iterator/flux-native` | 19.3 ms | 0.37 ms | 18.5 ms | 20.4 ms | 2.1 MiB | 593.3 M | 1.00× |
| `iterator/flux-native-direct` | 1.81 ms | 0.09 ms | 1.67 ms | 2.13 ms | 2.1 MiB | 25.2 M | 0.09× |
| `iterator/rust` | 1.57 ms | 0.19 ms | 1.35 ms | 2.16 ms | 1.9 MiB | 16.4 M | 0.08× |
| `iterator/python` | 75.0 ms | 2.23 ms | 71.4 ms | 82.8 ms | 10.2 MiB | 2.03 G | 3.89× |
| `iterator/haskell` | 16.6 ms | 0.52 ms | 15.1 ms | 17.1 ms | 11.4 MiB | 57.7 M | 0.86× |
| `iterator/ocaml` | 28.1 ms | 1.04 ms | 26.7 ms | 31.8 ms | 4.8 MiB | 313.8 M | 1.46× |
| `iterator/koka` | 8.87 ms | 0.15 ms | 8.58 ms | 9.27 ms | 3.0 MiB | 276.0 M | 0.46× |
| `iterator/erlang` | 80.2 ms | 1.21 ms | 78.3 ms | 83.6 ms | 60.9 MiB | 1.59 G | 4.16× |
| `iterator/elixir` | 156.0 ms | 1.94 ms | 153.3 ms | 162.0 ms | 67.9 MiB | 2.55 G | 8.09× |
| `iterator/go` | 2.16 ms | 0.13 ms | 1.96 ms | 2.45 ms | 4.4 MiB | 25.9 M | 0.11× |

VM / native: 65.91×

Effect overhead (with handlers / direct style): VM 4.19×, native 10.66×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/iterator.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `iterator/flux` | 1.271 s | 1.252 s | 1.015× | 0.663 | within noise | 1.0001× |
| `iterator/flux-direct` | 303.3 ms | 300.0 ms | 1.011× | 0.064 | within noise | 1.0006× |
| `iterator/flux-native` | 19.3 ms | 19.2 ms | 1.005× | 0.247 | within noise | 1.0001× |
| `iterator/flux-native-direct` | 1.81 ms | 1.73 ms | 1.047× | 0.000 | slower | 0.9992× |
| `iterator/rust` | 1.57 ms | 1.43 ms | 1.100× | 0.000 | slower | 1.0014× |
| `iterator/python` | 75.0 ms | 74.1 ms | 1.012× | 0.060 | within noise | 1.0007× |
| `iterator/haskell` | 16.6 ms | 16.8 ms | 0.988× | 0.102 | within noise | 1.0009× |
| `iterator/ocaml` | 28.1 ms | 27.1 ms | 1.036× | 0.000 | slower | 1.0013× |
| `iterator/erlang` | 80.2 ms | 78.2 ms | 1.025× | 0.000 | slower | 0.9966× |
| `iterator/elixir` | 156.0 ms | 150.7 ms | 1.035× | 0.000 | slower | 1.0102× |
| `iterator/go` | 2.16 ms | 2.09 ms | 1.033× | 0.006 | slower | 1.0003× |

Geomean of now / baseline: 1.027×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 38 | 38 | +0.00% |
| `aether_dups` | 3 | 3 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6169 | 6169 | +0.00% |
| `compiler_allocs` | 1985333 | 1985306 | +0.00% |
| `core_size` | 269 | 269 | +0.00% |
| `vm_allocs` | 52003060 | 52003060 | +0.00% |
| `vm_instructions` | 34001942 | 34001942 | +0.00% |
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

- Generated: 2026-12-05 18:00 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000000 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `counter/flux` | 1.341 s | 9.26 ms | 1.331 s | 1.350 s | 18.8 MiB | 36.81 G | 36.36× |
| `counter/flux-direct` | 292.6 ms | 7.72 ms | 287.1 ms | 312.9 ms | 18.7 MiB | 7.89 G | 7.93× |
| `counter/flux-native` | 36.9 ms | 0.52 ms | 35.6 ms | 37.9 ms | 2.1 MiB | 1.13 G | 1.00× |
| `counter/flux-native-direct` | 2.17 ms | 0.07 ms | 2.07 ms | 2.31 ms | 2.1 MiB | 25.2 M | 0.06× |
| `counter/rust` | 1.16 ms | 0.07 ms | 1.05 ms | 1.36 ms | 2.0 MiB | 13.8 M | 0.03× |
| `counter/python` | 72.1 ms | 2.10 ms | 68.5 ms | 80.6 ms | 10.2 MiB | 1.92 G | 1.96× |
| `counter/haskell` | 16.8 ms | 0.60 ms | 14.6 ms | 17.7 ms | 11.4 MiB | 55.7 M | 0.46× |
| `counter/ocaml` | 47.0 ms | 0.40 ms | 46.4 ms | 49.2 ms | 4.8 MiB | 563.7 M | 1.27× |
| `counter/koka` | 11.6 ms | 0.78 ms | 10.8 ms | 15.0 ms | 3.0 MiB | 362.0 M | 0.31× |
| `counter/erlang` | 79.9 ms | 4.54 ms | 75.9 ms | 97.6 ms | 61.0 MiB | 1.59 G | 2.17× |
| `counter/elixir` | 152.2 ms | 2.87 ms | 149.8 ms | 163.5 ms | 67.7 MiB | 2.53 G | 4.13× |
| `counter/go` | 2.08 ms | 0.09 ms | 1.91 ms | 2.33 ms | 4.4 MiB | 23.9 M | 0.06× |

VM / native: 36.36×

Effect overhead (with handlers / direct style): VM 4.58×, native 17.02×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/counter.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `counter/flux` | 1.341 s | 1.328 s | 1.009× | 0.190 | within noise | 0.9999× |
| `counter/flux-direct` | 292.6 ms | 287.4 ms | 1.018× | 0.026 | slower | 0.9999× |
| `counter/flux-native` | 36.9 ms | 36.6 ms | 1.007× | 0.019 | slower | 1.0000× |
| `counter/flux-native-direct` | 2.17 ms | 2.13 ms | 1.018× | 0.008 | slower | 1.0002× |
| `counter/rust` | 1.16 ms | 1.17 ms | 0.996× | 0.482 | within noise | 0.9994× |
| `counter/python` | 72.1 ms | 70.8 ms | 1.018× | 0.001 | slower | 1.0001× |
| `counter/haskell` | 16.8 ms | 17.0 ms | 0.991× | 0.187 | within noise | 0.9962× |
| `counter/ocaml` | 47.0 ms | 46.8 ms | 1.004× | 0.002 | slower | 1.0002× |
| `counter/erlang` | 79.9 ms | 78.2 ms | 1.022× | 0.100 | within noise | 1.0036× |
| `counter/elixir` | 152.2 ms | 150.8 ms | 1.009× | 0.010 | slower | 1.0012× |
| `counter/go` | 2.08 ms | 2.06 ms | 1.011× | 0.131 | within noise | 1.0005× |

Geomean of now / baseline: 1.009×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 38 | 38 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6127 | 6127 | +0.00% |
| `compiler_allocs` | 1983698 | 1983829 | -0.01% |
| `core_size` | 254 | 254 | +0.00% |
| `vm_allocs` | 48002993 | 48002993 | +0.00% |
| `vm_instructions` | 44001905 | 44001905 | +0.00% |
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

- Generated: 2026-12-05 18:01 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 17 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `generator/flux` | 1.115 s | 11.8 ms | 1.101 s | 1.124 s | 18.9 MiB | 30.55 G | 88.79× |
| `generator/flux-direct` | 175.6 ms | 2.34 ms | 172.7 ms | 180.5 ms | 18.8 MiB | 3.82 G | 13.99× |
| `generator/flux-native` | 12.6 ms | 0.20 ms | 12.1 ms | 13.0 ms | 2.0 MiB | 311.5 M | 1.00× |
| `generator/flux-native-direct` | 1.68 ms | 0.07 ms | 1.56 ms | 1.85 ms | 2.1 MiB | 26.1 M | 0.13× |
| `generator/rust` | 1.28 ms | 0.07 ms | 1.17 ms | 1.55 ms | 2.0 MiB | 15.8 M | 0.10× |
| `generator/python` | 24.2 ms | 0.45 ms | 23.5 ms | 25.3 ms | 10.2 MiB | 423.0 M | 1.93× |
| `generator/haskell` | 16.9 ms | 0.77 ms | 14.0 ms | 18.3 ms | 11.4 MiB | 56.9 M | 1.35× |
| `generator/ocaml` | 4.93 ms | 0.38 ms | 4.57 ms | 6.48 ms | 4.8 MiB | 45.2 M | 0.39× |
| `generator/koka` | 14.1 ms | 0.25 ms | 13.6 ms | 14.8 ms | 3.0 MiB | 350.1 M | 1.12× |
| `generator/erlang` | 77.3 ms | 1.15 ms | 73.7 ms | 79.7 ms | 61.0 MiB | 1.55 G | 6.16× |
| `generator/elixir` | 150.8 ms | 1.25 ms | 148.5 ms | 153.9 ms | 67.8 MiB | 2.50 G | 12.02× |
| `generator/go` | 1.76 ms | 0.09 ms | 1.62 ms | 2.13 ms | 4.4 MiB | 21.6 M | 0.14× |

VM / native: 88.79×

Effect overhead (with handlers / direct style): VM 6.35×, native 7.48×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/generator.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `generator/flux` | 1.115 s | 1.092 s | 1.021× | 0.190 | within noise | 1.0003× |
| `generator/flux-direct` | 175.6 ms | 172.3 ms | 1.019× | 0.000 | slower | 0.9999× |
| `generator/flux-native` | 12.6 ms | 12.3 ms | 1.017× | 0.000 | slower | 1.0000× |
| `generator/flux-native-direct` | 1.68 ms | 1.65 ms | 1.016× | 0.034 | slower | 1.0000× |
| `generator/rust` | 1.28 ms | 1.28 ms | 0.999× | 0.828 | within noise | 0.9999× |
| `generator/python` | 24.2 ms | 23.8 ms | 1.019× | 0.000 | slower | 1.0002× |
| `generator/haskell` | 16.9 ms | 16.7 ms | 1.013× | 0.248 | within noise | 1.0041× |
| `generator/ocaml` | 4.93 ms | 4.92 ms | 1.001× | 0.537 | within noise | 1.0004× |
| `generator/erlang` | 77.3 ms | 76.5 ms | 1.010× | 0.001 | slower | 1.0024× |
| `generator/elixir` | 150.8 ms | 149.6 ms | 1.008× | 0.004 | slower | 1.0006× |
| `generator/go` | 1.76 ms | 1.76 ms | 0.997× | 0.762 | within noise | 1.0002× |

Geomean of now / baseline: 1.011×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 42 | 42 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6405 | 6405 | +0.00% |
| `compiler_allocs` | 2001620 | 2001585 | +0.00% |
| `core_size` | 311 | 311 | +0.00% |
| `vm_allocs` | 62367542 | 62367542 | +0.00% |
| `vm_instructions` | 11536447 | 11536447 | +0.00% |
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

- Generated: 2026-12-05 18:01 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `triples/flux` | 1.418 s | 1.57 ms | 1.416 s | 1.419 s | 19.0 MiB | 36.72 G | 10.82× |
| `triples/flux-direct` | 310.4 ms | 3.69 ms | 305.0 ms | 316.0 ms | 18.8 MiB | 8.16 G | 2.37× |
| `triples/flux-native` | 131.0 ms | 3.49 ms | 128.2 ms | 143.6 ms | 2.2 MiB | 3.50 G | 1.00× |
| `triples/flux-native-direct` | 1.68 ms | 0.08 ms | 1.55 ms | 1.93 ms | 2.1 MiB | 24.8 M | 0.01× |
| `triples/rust` | 1.66 ms | 0.05 ms | 1.58 ms | 1.79 ms | 2.0 MiB | 23.3 M | 0.01× |
| `triples/python` | 47.1 ms | 0.94 ms | 45.4 ms | 49.5 ms | 10.2 MiB | 1.20 G | 0.36× |
| `triples/haskell` | 16.3 ms | 0.76 ms | 13.8 ms | 17.5 ms | 11.4 MiB | 60.8 M | 0.12× |
| `triples/ocaml` | 2.25 ms | 0.26 ms | 2.01 ms | 3.11 ms | 2.6 MiB | 40.7 M | 0.02× |
| `triples/koka` | 203.7 ms | 0.88 ms | 202.5 ms | 205.3 ms | 3.0 MiB | 5.65 G | 1.55× |
| `triples/erlang` | 78.3 ms | 0.86 ms | 76.1 ms | 80.0 ms | 60.9 MiB | 1.59 G | 0.60× |
| `triples/elixir` | 153.3 ms | 3.60 ms | 150.4 ms | 166.9 ms | 67.6 MiB | 2.53 G | 1.17× |
| `triples/go` | 2.37 ms | 0.11 ms | 2.17 ms | 2.62 ms | 4.4 MiB | 38.0 M | 0.02× |

VM / native: 10.82×

Effect overhead (with handlers / direct style): VM 4.57×, native 77.84×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/triples.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `triples/flux` | 1.418 s | 1.383 s | 1.025× | 0.081 | within noise | 0.9995× |
| `triples/flux-direct` | 310.4 ms | 307.5 ms | 1.010× | 0.133 | within noise | 1.0002× |
| `triples/flux-native` | 131.0 ms | 127.1 ms | 1.031× | 0.000 | slower | 1.0001× |
| `triples/flux-native-direct` | 1.68 ms | 1.68 ms | 1.002× | 0.657 | within noise | 1.0001× |
| `triples/rust` | 1.66 ms | 1.65 ms | 1.011× | 0.050 | slower | 1.0001× |
| `triples/python` | 47.1 ms | 46.6 ms | 1.012× | 0.009 | slower | 1.0002× |
| `triples/haskell` | 16.3 ms | 16.5 ms | 0.987× | 0.053 | within noise | 1.0002× |
| `triples/ocaml` | 2.25 ms | 2.23 ms | 1.007× | 0.465 | within noise | 1.0000× |
| `triples/erlang` | 78.3 ms | 79.1 ms | 0.990× | 0.615 | within noise | 1.0014× |
| `triples/elixir` | 153.3 ms | 150.8 ms | 1.016× | 0.000 | slower | 0.9975× |
| `triples/go` | 2.37 ms | 2.36 ms | 1.008× | 0.357 | within noise | 1.0002× |

Geomean of now / baseline: 1.009×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 42 | 42 | +0.00% |
| `aether_dups` | 3 | 3 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6215 | 6215 | +0.00% |
| `compiler_allocs` | 1994852 | 1994814 | +0.00% |
| `core_size` | 344 | 344 | +0.00% |
| `vm_allocs` | 36041563 | 36041563 | +0.00% |
| `vm_instructions` | 50774017 | 50774017 | +0.00% |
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

- Generated: 2026-12-05 18:02 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 11 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `tree_explore/flux` | 980.1 ms | 13.5 ms | 965.3 ms | 991.8 ms | 19.8 MiB | 26.20 G | 143.85× |
| `tree_explore/flux-direct` | 685.5 ms | 11.8 ms | 672.4 ms | 699.5 ms | 19.7 MiB | 19.34 G | 100.61× |
| `tree_explore/flux-native` | 6.81 ms | 0.14 ms | 6.55 ms | 7.14 ms | 2.2 MiB | 156.9 M | 1.00× |
| `tree_explore/flux-native-direct` | 3.63 ms | 0.07 ms | 3.53 ms | 3.78 ms | 2.2 MiB | 60.4 M | 0.53× |
| `tree_explore/rust` | 2.00 ms | 0.08 ms | 1.88 ms | 2.33 ms | 2.2 MiB | 40.1 M | 0.29× |
| `tree_explore/python` | 41.8 ms | 0.43 ms | 40.8 ms | 42.5 ms | 10.6 MiB | 907.9 M | 6.13× |
| `tree_explore/haskell` | 15.8 ms | 0.37 ms | 13.9 ms | 16.2 ms | 11.4 MiB | 105.0 M | 2.32× |
| `tree_explore/ocaml` | 2.35 ms | 0.11 ms | 2.19 ms | 2.69 ms | 5.0 MiB | 43.0 M | 0.35× |
| `tree_explore/koka` | 5.08 ms | 0.10 ms | 4.89 ms | 5.38 ms | 3.1 MiB | 111.7 M | 0.75× |
| `tree_explore/erlang` | 78.6 ms | 0.81 ms | 76.9 ms | 80.3 ms | 61.0 MiB | 1.58 G | 11.53× |
| `tree_explore/elixir` | 154.2 ms | 3.78 ms | 151.0 ms | 166.4 ms | 67.9 MiB | 2.55 G | 22.63× |
| `tree_explore/go` | 2.16 ms | 0.08 ms | 2.00 ms | 2.42 ms | 6.5 MiB | 32.0 M | 0.32× |

VM / native: 143.85×

Effect overhead (with handlers / direct style): VM 1.43×, native 1.88×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/tree_explore.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `tree_explore/flux` | 980.1 ms | 953.7 ms | 1.028× | 0.081 | within noise | 1.0000× |
| `tree_explore/flux-direct` | 685.5 ms | 661.8 ms | 1.036× | 0.030 | slower | 1.0001× |
| `tree_explore/flux-native` | 6.81 ms | 6.72 ms | 1.013× | 0.001 | slower | 0.9999× |
| `tree_explore/flux-native-direct` | 3.63 ms | 3.64 ms | 0.996× | 0.270 | within noise | 1.0001× |
| `tree_explore/rust` | 2.00 ms | 1.98 ms | 1.008× | 0.366 | within noise | 1.0006× |
| `tree_explore/python` | 41.8 ms | 41.1 ms | 1.017× | 0.000 | slower | 1.0002× |
| `tree_explore/haskell` | 15.8 ms | 15.8 ms | 1.000× | 0.915 | within noise | 1.0033× |
| `tree_explore/ocaml` | 2.35 ms | 2.35 ms | 0.999× | 0.904 | within noise | 1.0001× |
| `tree_explore/erlang` | 78.6 ms | 77.5 ms | 1.014× | 0.000 | slower | 0.9971× |
| `tree_explore/elixir` | 154.2 ms | 151.9 ms | 1.015× | 0.002 | slower | 1.0013× |
| `tree_explore/go` | 2.16 ms | 2.14 ms | 1.010× | 0.216 | within noise | 1.0010× |

Geomean of now / baseline: 1.012×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 46 | 46 | +0.00% |
| `aether_dups` | 11 | 11 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6555 | 6555 | +0.00% |
| `compiler_allocs` | 2019853 | 2019838 | +0.00% |
| `core_size` | 437 | 437 | +0.00% |
| `vm_allocs` | 43250930 | 43250930 | +0.00% |
| `vm_instructions` | 33703217 | 33703217 | +0.00% |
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

- Generated: 2026-12-06 10:32 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 1500 (smoke)
- Toolchains: flux ba7c7fb5; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `parsing_dollars/flux` | 1.182 s | 1.88 ms | 1.180 s | 1.184 s | 19.0 MiB | 34.96 G | 74.62× |
| `parsing_dollars/flux-direct` | 376.8 ms | 3.88 ms | 369.6 ms | 380.9 ms | 18.7 MiB | 10.96 G | 23.79× |
| `parsing_dollars/flux-native` | 15.8 ms | 0.30 ms | 15.1 ms | 16.8 ms | 2.1 MiB | 485.6 M | 1.00× |
| `parsing_dollars/flux-native-direct` | 2.85 ms | 0.74 ms | 2.26 ms | 4.35 ms | 2.1 MiB | 33.1 M | 0.18× |
| `parsing_dollars/rust` | 1.16 ms | 0.07 ms | 1.05 ms | 1.34 ms | 2.0 MiB | 13.6 M | 0.07× |
| `parsing_dollars/python` | 61.7 ms | 2.19 ms | 58.1 ms | 67.9 ms | 8.8 MiB | 1.58 G | 3.89× |
| `parsing_dollars/haskell` | 16.6 ms | 0.40 ms | 14.6 ms | 17.2 ms | 11.4 MiB | 54.2 M | 1.05× |
| `parsing_dollars/ocaml` | 16.4 ms | 0.34 ms | 16.1 ms | 18.4 ms | 4.9 MiB | 188.5 M | 1.03× |
| `parsing_dollars/koka` | 10.1 ms | 0.21 ms | 9.72 ms | 10.6 ms | 3.0 MiB | 310.3 M | 0.64× |
| `parsing_dollars/erlang` | 81.5 ms | 2.34 ms | 78.6 ms | 93.6 ms | 75.9 MiB | 1.63 G | 5.14× |
| `parsing_dollars/elixir` | 156.1 ms | 1.28 ms | 154.1 ms | 159.1 ms | 82.4 MiB | 2.57 G | 9.86× |
| `parsing_dollars/go` | 2.25 ms | 0.10 ms | 2.09 ms | 2.63 ms | 4.5 MiB | 34.8 M | 0.14× |

VM / native: 74.62×

Effect overhead (with handlers / direct style): VM 3.14×, native 5.56×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/parsing_dollars.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `parsing_dollars/flux` | 1.182 s | 1.016 s | 1.163× | 0.081 | within noise | 1.1927× |
| `parsing_dollars/flux-direct` | 376.8 ms | 366.2 ms | 1.029× | 0.001 | slower | 1.0530× |
| `parsing_dollars/flux-native` | 15.8 ms | 44.1 ms | 0.359× | 0.000 | faster | 0.3795× |
| `parsing_dollars/flux-native-direct` | 2.85 ms | 2.30 ms | 1.239× | 0.000 | slower | 0.9952× |
| `parsing_dollars/rust` | 1.16 ms | 1.15 ms | 1.008× | 0.707 | within noise | 0.9856× |
| `parsing_dollars/python` | 61.7 ms | 63.1 ms | 0.977× | 0.003 | faster | 0.9994× |
| `parsing_dollars/haskell` | 16.6 ms | 16.9 ms | 0.985× | 0.003 | faster | 0.9961× |
| `parsing_dollars/ocaml` | 16.4 ms | 16.3 ms | 1.004× | 0.000 | slower | 0.9988× |
| `parsing_dollars/koka` | 10.1 ms | 10.4 ms | 0.971× | 0.000 | faster | 0.9994× |
| `parsing_dollars/erlang` | 81.5 ms | 78.8 ms | 1.034× | 0.000 | slower | 1.0221× |
| `parsing_dollars/elixir` | 156.1 ms | 152.4 ms | 1.025× | 0.000 | slower | 1.0138× |
| `parsing_dollars/go` | 2.25 ms | 2.23 ms | 1.008× | 0.454 | within noise | 0.9960× |

Geomean of now / baseline: 0.950×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 40 | 40 | +0.00% |
| `aether_dups` | 5 | 4 | +25.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6415 | 6411 | +0.06% |
| `compiler_allocs` | 2002364 | 2001953 | +0.02% |
| `core_size` | 358 | 353 | +1.42% |
| `vm_allocs` | 42909232 | 41781979 | +2.70% |
| `vm_instructions` | 42854036 | 42854035 | +0.00% |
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

- Generated: 2026-12-05 18:02 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 33 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `fibonacci_recursive/flux` | 1.097 s | 7.52 ms | 1.088 s | 1.101 s | 18.7 MiB | 32.72 G | 78.87× |
| `fibonacci_recursive/flux-native` | 13.9 ms | 0.30 ms | 13.4 ms | 15.1 ms | 2.1 MiB | 214.9 M | 1.00× |
| `fibonacci_recursive/rust` | 6.25 ms | 0.23 ms | 5.88 ms | 6.74 ms | 2.0 MiB | 113.0 M | 0.45× |
| `fibonacci_recursive/python` | 481.5 ms | 9.11 ms | 472.9 ms | 491.7 ms | 10.2 MiB | 13.91 G | 34.63× |
| `fibonacci_recursive/haskell` | 23.3 ms | 6.17 ms | 15.6 ms | 29.2 ms | 11.4 MiB | 252.2 M | 1.67× |
| `fibonacci_recursive/ocaml` | 10.4 ms | 0.52 ms | 9.67 ms | 11.4 ms | 2.7 MiB | 236.1 M | 0.75× |
| `fibonacci_recursive/koka` | 9.10 ms | 0.31 ms | 8.58 ms | 9.97 ms | 3.0 MiB | 275.2 M | 0.65× |
| `fibonacci_recursive/erlang` | 89.2 ms | 2.11 ms | 86.1 ms | 98.3 ms | 61.0 MiB | 1.88 G | 6.42× |
| `fibonacci_recursive/elixir` | 162.7 ms | 2.52 ms | 160.0 ms | 171.8 ms | 67.9 MiB | 2.81 G | 11.70× |
| `fibonacci_recursive/go` | 10.00 ms | 0.37 ms | 9.14 ms | 10.6 ms | 4.4 MiB | 208.0 M | 0.72× |

VM / native: 78.87×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/fibonacci_recursive.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `fibonacci_recursive/flux` | 1.097 s | 1.066 s | 1.029× | 0.081 | within noise | 0.9999× |
| `fibonacci_recursive/flux-native` | 13.9 ms | 14.0 ms | 0.990× | 0.296 | within noise | 1.0000× |
| `fibonacci_recursive/rust` | 6.25 ms | 6.21 ms | 1.007× | 0.336 | within noise | 1.0002× |
| `fibonacci_recursive/python` | 481.5 ms | 468.1 ms | 1.029× | 0.005 | slower | 1.0001× |
| `fibonacci_recursive/haskell` | 23.3 ms | 19.7 ms | 1.180× | 0.000 | slower | 1.0001× |
| `fibonacci_recursive/ocaml` | 10.4 ms | 10.4 ms | 1.005× | 0.091 | within noise | 1.0000× |
| `fibonacci_recursive/erlang` | 89.2 ms | 90.9 ms | 0.982× | 0.203 | within noise | 1.0022× |
| `fibonacci_recursive/elixir` | 162.7 ms | 161.2 ms | 1.009× | 0.002 | slower | 0.9988× |
| `fibonacci_recursive/go` | 10.00 ms | 9.89 ms | 1.011× | 0.234 | within noise | 1.0002× |

Geomean of now / baseline: 1.025×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 38 | 38 | +0.00% |
| `aether_dups` | 1 | 1 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6083 | 6083 | +0.00% |
| `compiler_allocs` | 1979535 | 1979531 | +0.00% |
| `core_size` | 251 | 251 | +0.00% |
| `vm_allocs` | 2972 | 2972 | +0.00% |
| `vm_instructions` | 147444883 | 147444883 | +0.00% |
<!-- fibonacci-recursive-report:end -->

## Product with Early Exit

effect-handlers-bench's `product_early`: the product of [1000, 999, …, 0], left through
an `Abort` effect at the first zero, whose clause returns without resuming. That runs
100,000 times. The direct-style twin returns 0 at the zero and multiplies it back up
through the 1000 frames above.

Natively, each `handle` whose clause doesn't resume leaves stack behind, so about a
million turns crash ([KI-230](../docs/known_issues.md#ki-230)); the suite's 100,000 run.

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

- Generated: 2026-12-05 18:03 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `product_early/flux` | 916.2 ms | 9.53 ms | 908.6 ms | 926.9 ms | 19.1 MiB | 26.73 G | 29.00× |
| `product_early/flux-direct` | 954.4 ms | 6.51 ms | 949.2 ms | 961.7 ms | 19.1 MiB | 28.07 G | 30.21× |
| `product_early/flux-native` | 31.6 ms | 0.46 ms | 30.8 ms | 32.9 ms | 2.2 MiB | 625.1 M | 1.00× |
| `product_early/flux-native-direct` | 2.70 ms | 0.10 ms | 2.38 ms | 3.00 ms | 2.1 MiB | 27.4 M | 0.09× |
| `product_early/rust` | 1.18 ms | 0.07 ms | 1.11 ms | 1.45 ms | 2.0 MiB | 14.3 M | 0.04× |
| `product_early/python` | 135.0 ms | 2.02 ms | 132.0 ms | 138.9 ms | 11.2 MiB | 2.86 G | 4.27× |
| `product_early/haskell` | 15.7 ms | 0.54 ms | 13.6 ms | 16.1 ms | 11.4 MiB | 137.9 M | 0.50× |
| `product_early/ocaml` | 5.87 ms | 0.17 ms | 5.59 ms | 6.32 ms | 44.6 MiB | 73.1 M | 0.19× |
| `product_early/koka` | 28.2 ms | 0.48 ms | 27.7 ms | 31.0 ms | 3.1 MiB | 436.9 M | 0.89× |
| `product_early/erlang` | 87.5 ms | 2.92 ms | 85.6 ms | 103.0 ms | 60.9 MiB | 1.62 G | 2.77× |
| `product_early/elixir` | 161.7 ms | 0.96 ms | 159.8 ms | 163.0 ms | 67.9 MiB | 2.57 G | 5.12× |
| `product_early/go` | 7.67 ms | 0.19 ms | 7.18 ms | 8.08 ms | 4.5 MiB | 45.2 M | 0.24× |

VM / native: 29.00×

Effect overhead (with handlers / direct style): VM 0.96×, native 11.68×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/product_early.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `product_early/flux` | 916.2 ms | 897.7 ms | 1.021× | 0.081 | within noise | 1.0000× |
| `product_early/flux-direct` | 954.4 ms | 937.3 ms | 1.018× | 0.081 | within noise | 1.0001× |
| `product_early/flux-native` | 31.6 ms | 31.5 ms | 1.004× | 0.136 | within noise | 1.0001× |
| `product_early/flux-native-direct` | 2.70 ms | 2.66 ms | 1.016× | 0.069 | within noise | 1.0007× |
| `product_early/rust` | 1.18 ms | 1.17 ms | 1.008× | 0.537 | within noise | 1.0006× |
| `product_early/python` | 135.0 ms | 132.3 ms | 1.020× | 0.000 | slower | 1.0002× |
| `product_early/haskell` | 15.7 ms | 15.6 ms | 1.005× | 0.406 | within noise | 1.0001× |
| `product_early/ocaml` | 5.87 ms | 5.78 ms | 1.016× | 0.008 | slower | 0.9959× |
| `product_early/erlang` | 87.5 ms | 86.8 ms | 1.009× | 0.056 | within noise | 1.0016× |
| `product_early/elixir` | 161.7 ms | 159.9 ms | 1.011× | 0.000 | slower | 1.0063× |
| `product_early/go` | 7.67 ms | 7.58 ms | 1.011× | 0.043 | slower | 0.9994× |

Geomean of now / baseline: 1.013×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 1 | 1 | +0.00% |
| `aether_drops` | 37 | 37 | +0.00% |
| `aether_dups` | 2 | 2 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6225 | 6225 | +0.00% |
| `compiler_allocs` | 1992133 | 1992312 | -0.01% |
| `core_size` | 310 | 310 | +0.00% |
| `vm_allocs` | 40071997 | 40071997 | +0.00% |
| `vm_instructions` | 62122915 | 62122915 | +0.00% |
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

- Generated: 2026-12-05 18:03 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 400 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `resume_nontail/flux` | 486.6 ms | 3.55 ms | 479.7 ms | 489.9 ms | 19.0 MiB | 13.29 G | 21.60× |
| `resume_nontail/flux-direct` | 315.5 ms | 9.66 ms | 309.9 ms | 340.9 ms | 18.9 MiB | 8.41 G | 14.01× |
| `resume_nontail/flux-native` | 22.5 ms | 0.28 ms | 21.9 ms | 23.2 ms | 2.2 MiB | 475.1 M | 1.00× |
| `resume_nontail/flux-native-direct` | 3.78 ms | 0.12 ms | 3.58 ms | 4.17 ms | 2.1 MiB | 32.4 M | 0.17× |
| `resume_nontail/rust` | 3.07 ms | 0.11 ms | 2.95 ms | 3.57 ms | 2.0 MiB | 24.7 M | 0.14× |
| `resume_nontail/python` | 63.3 ms | 0.73 ms | 62.0 ms | 66.5 ms | 10.5 MiB | 1.43 G | 2.81× |
| `resume_nontail/haskell` | 15.9 ms | 0.56 ms | 14.0 ms | 16.4 ms | 11.4 MiB | 62.5 M | 0.70× |
| `resume_nontail/ocaml` | 10.1 ms | 0.27 ms | 9.71 ms | 11.2 ms | 4.9 MiB | 91.9 M | 0.45× |
| `resume_nontail/koka` | 24.6 ms | 0.64 ms | 24.0 ms | 28.3 ms | 3.0 MiB | 597.1 M | 1.09× |
| `resume_nontail/erlang` | 79.9 ms | 1.05 ms | 77.5 ms | 82.5 ms | 61.0 MiB | 1.59 G | 3.55× |
| `resume_nontail/elixir` | 153.8 ms | 0.90 ms | 152.0 ms | 155.6 ms | 67.6 MiB | 2.53 G | 6.83× |
| `resume_nontail/go` | 3.73 ms | 0.13 ms | 3.44 ms | 4.00 ms | 4.5 MiB | 30.2 M | 0.17× |

VM / native: 21.60×

Effect overhead (with handlers / direct style): VM 1.54×, native 5.95×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/resume_nontail.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `resume_nontail/flux` | 486.6 ms | 481.4 ms | 1.011× | 0.045 | slower | 1.0004× |
| `resume_nontail/flux-direct` | 315.5 ms | 310.1 ms | 1.017× | 0.017 | slower | 1.0002× |
| `resume_nontail/flux-native` | 22.5 ms | 22.5 ms | 0.999× | 0.570 | within noise | 1.0001× |
| `resume_nontail/flux-native-direct` | 3.78 ms | 3.74 ms | 1.011× | 0.153 | within noise | 1.0002× |
| `resume_nontail/rust` | 3.07 ms | 3.04 ms | 1.012× | 0.102 | within noise | 1.0004× |
| `resume_nontail/python` | 63.3 ms | 63.0 ms | 1.004× | 0.032 | slower | 1.0001× |
| `resume_nontail/haskell` | 15.9 ms | 16.1 ms | 0.987× | 0.001 | faster | 0.9962× |
| `resume_nontail/ocaml` | 10.1 ms | 10.0 ms | 1.005× | 0.316 | within noise | 1.0004× |
| `resume_nontail/erlang` | 79.9 ms | 79.9 ms | 1.000× | 0.048 | slower | 1.0021× |
| `resume_nontail/elixir` | 153.8 ms | 170.2 ms | 0.904× | 0.001 | faster | 0.9995× |
| `resume_nontail/go` | 3.73 ms | 3.89 ms | 0.960× | 0.130 | within noise | 0.9975× |

Geomean of now / baseline: 0.991×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 39 | 39 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6255 | 6255 | +0.00% |
| `compiler_allocs` | 1991783 | 1991862 | -0.00% |
| `core_size` | 307 | 307 | +0.00% |
| `vm_allocs` | 16416997 | 16416997 | +0.00% |
| `vm_instructions` | 24830895 | 24830895 | +0.00% |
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

- Generated: 2026-12-05 18:04 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 10 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `nqueens_choice/flux` | 1.043 s | 1.93 ms | 1.041 s | 1.045 s | 19.0 MiB | 28.26 G | 56.26× |
| `nqueens_choice/flux-direct` | 771.5 ms | 8.77 ms | 765.2 ms | 781.5 ms | 18.8 MiB | 21.57 G | 41.63× |
| `nqueens_choice/flux-native` | 18.5 ms | 0.30 ms | 17.8 ms | 19.2 ms | 2.1 MiB | 462.4 M | 1.00× |
| `nqueens_choice/flux-native-direct` | 3.57 ms | 0.17 ms | 3.30 ms | 4.22 ms | 2.1 MiB | 45.0 M | 0.19× |
| `nqueens_choice/rust` | 3.50 ms | 0.16 ms | 3.26 ms | 3.97 ms | 2.0 MiB | 42.3 M | 0.19× |
| `nqueens_choice/python` | 75.2 ms | 2.50 ms | 70.6 ms | 80.2 ms | 10.3 MiB | 1.88 G | 4.06× |
| `nqueens_choice/haskell` | 16.2 ms | 0.56 ms | 13.9 ms | 16.7 ms | 11.4 MiB | 102.6 M | 0.87× |
| `nqueens_choice/ocaml` | 3.85 ms | 0.20 ms | 3.61 ms | 4.47 ms | 3.5 MiB | 48.6 M | 0.21× |
| `nqueens_choice/koka` | 27.0 ms | 0.38 ms | 26.3 ms | 28.2 ms | 3.0 MiB | 716.6 M | 1.46× |
| `nqueens_choice/erlang` | 79.9 ms | 0.91 ms | 77.4 ms | 82.3 ms | 61.0 MiB | 1.60 G | 4.31× |
| `nqueens_choice/elixir` | 153.1 ms | 1.33 ms | 151.1 ms | 157.6 ms | 67.7 MiB | 2.54 G | 8.26× |
| `nqueens_choice/go` | 3.77 ms | 0.18 ms | 3.43 ms | 4.19 ms | 5.0 MiB | 39.3 M | 0.20× |

VM / native: 56.26×

Effect overhead (with handlers / direct style): VM 1.35×, native 5.20×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/nqueens_choice.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `nqueens_choice/flux` | 1.043 s | 1.049 s | 0.994× | 1.000 | within noise | 0.9998× |
| `nqueens_choice/flux-direct` | 771.5 ms | 753.5 ms | 1.024× | 0.081 | within noise | 1.0001× |
| `nqueens_choice/flux-native` | 18.5 ms | 17.8 ms | 1.042× | 0.000 | slower | 1.0002× |
| `nqueens_choice/flux-native-direct` | 3.57 ms | 3.37 ms | 1.059× | 0.000 | slower | 1.0001× |
| `nqueens_choice/rust` | 3.50 ms | 3.35 ms | 1.045× | 0.000 | slower | 1.0005× |
| `nqueens_choice/python` | 75.2 ms | 73.5 ms | 1.024× | 0.001 | slower | 1.0002× |
| `nqueens_choice/haskell` | 16.2 ms | 15.8 ms | 1.023× | 0.000 | slower | 1.0004× |
| `nqueens_choice/ocaml` | 3.85 ms | 3.87 ms | 0.996× | 0.899 | within noise | 1.0000× |
| `nqueens_choice/erlang` | 79.9 ms | 79.2 ms | 1.008× | 0.002 | slower | 1.0025× |
| `nqueens_choice/elixir` | 153.1 ms | 157.5 ms | 0.972× | 0.100 | within noise | 0.9969× |
| `nqueens_choice/go` | 3.77 ms | 3.86 ms | 0.977× | 0.058 | within noise | 1.0009× |

Geomean of now / baseline: 1.015×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 1 | 1 | +0.00% |
| `aether_drops` | 42 | 42 | +0.00% |
| `aether_dups` | 5 | 5 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6347 | 6347 | +0.00% |
| `compiler_allocs` | 2003550 | 2003497 | +0.00% |
| `core_size` | 378 | 378 | +0.00% |
| `vm_allocs` | 35080227 | 35080227 | +0.00% |
| `vm_instructions` | 55187765 | 55187765 | +0.00% |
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

- Generated: 2026-12-05 18:04 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 6000 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `handler_sieve/flux` | 756.1 ms | 0.71 ms | 755.7 ms | 756.9 ms | 19.4 MiB | 22.65 G | 20.44× |
| `handler_sieve/flux-direct` | 966.5 ms | 11.4 ms | 957.0 ms | 979.1 ms | 18.9 MiB | 29.26 G | 26.13× |
| `handler_sieve/flux-native` | 37.0 ms | 1.56 ms | 35.0 ms | 46.8 ms | 2.4 MiB | 500.4 M | 1.00× |
| `handler_sieve/flux-native-direct` | 3.04 ms | 0.09 ms | 2.90 ms | 3.25 ms | 2.1 MiB | 57.6 M | 0.08× |
| `handler_sieve/rust` | 2.30 ms | 0.09 ms | 2.14 ms | 2.52 ms | 2.0 MiB | 31.7 M | 0.06× |
| `handler_sieve/python` | 51.4 ms | 1.11 ms | 49.2 ms | 54.3 ms | 10.3 MiB | 1.30 G | 1.39× |
| `handler_sieve/haskell` | 16.2 ms | 0.61 ms | 14.2 ms | 17.6 ms | 11.4 MiB | 167.6 M | 0.44× |
| `handler_sieve/ocaml` | 51.4 ms | 1.76 ms | 49.6 ms | 59.7 ms | 5.6 MiB | 364.2 M | 1.39× |
| `handler_sieve/koka` | 29.5 ms | 0.76 ms | 28.8 ms | 33.8 ms | 3.3 MiB | 329.9 M | 0.80× |
| `handler_sieve/erlang` | 79.6 ms | 1.30 ms | 77.8 ms | 83.7 ms | 61.0 MiB | 1.64 G | 2.15× |
| `handler_sieve/elixir` | 159.1 ms | 8.87 ms | 150.5 ms | 184.1 ms | 67.8 MiB | 2.57 G | 4.30× |
| `handler_sieve/go` | 2.75 ms | 0.15 ms | 2.53 ms | 3.12 ms | 4.5 MiB | 33.9 M | 0.07× |

VM / native: 20.44×

Effect overhead (with handlers / direct style): VM 0.78×, native 12.15×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/handler_sieve.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `handler_sieve/flux` | 756.1 ms | 758.7 ms | 0.997× | 0.663 | within noise | 1.0000× |
| `handler_sieve/flux-direct` | 966.5 ms | 954.7 ms | 1.012× | 0.383 | within noise | 1.0000× |
| `handler_sieve/flux-native` | 37.0 ms | 36.6 ms | 1.009× | 0.035 | slower | 1.0001× |
| `handler_sieve/flux-native-direct` | 3.04 ms | 2.98 ms | 1.021× | 0.000 | slower | 1.0002× |
| `handler_sieve/rust` | 2.30 ms | 2.23 ms | 1.028× | 0.000 | slower | 1.0000× |
| `handler_sieve/python` | 51.4 ms | 52.0 ms | 0.990× | 0.667 | within noise | 1.0000× |
| `handler_sieve/haskell` | 16.2 ms | 15.7 ms | 1.033× | 0.000 | slower | 1.0002× |
| `handler_sieve/ocaml` | 51.4 ms | 50.4 ms | 1.020× | 0.002 | slower | 1.0006× |
| `handler_sieve/erlang` | 79.6 ms | 79.4 ms | 1.002× | 0.363 | within noise | 1.0002× |
| `handler_sieve/elixir` | 159.1 ms | 152.4 ms | 1.044× | 0.001 | slower | 0.9984× |
| `handler_sieve/go` | 2.75 ms | 2.73 ms | 1.005× | 0.855 | within noise | 1.0003× |

Geomean of now / baseline: 1.014×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 46 | 46 | +0.00% |
| `aether_dups` | 3 | 3 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6162 | 6162 | +0.00% |
| `compiler_allocs` | 1988304 | 1988418 | -0.01% |
| `core_size` | 309 | 309 | +0.00% |
| `vm_allocs` | 20004010 | 20004010 | +0.00% |
| `vm_instructions` | 22278834 | 22278834 | +0.00% |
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

- Generated: 2026-12-05 18:04 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200000 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `mstate/flux` | 349.0 ms | 3.53 ms | 343.2 ms | 354.7 ms | 18.8 MiB | 8.32 G | 12.37× |
| `mstate/flux-direct` | 109.8 ms | 0.84 ms | 107.9 ms | 111.1 ms | 18.7 MiB | 2.03 G | 3.89× |
| `mstate/flux-native` | 28.2 ms | 0.84 ms | 27.1 ms | 31.3 ms | 86.2 MiB | 628.1 M | 1.00× |
| `mstate/flux-native-direct` | 1.35 ms | 0.06 ms | 1.26 ms | 1.46 ms | 2.1 MiB | 16.2 M | 0.05× |
| `mstate/rust` | 1.40 ms | 0.43 ms | 1.12 ms | 3.09 ms | 2.0 MiB | 13.9 M | 0.05× |
| `mstate/python` | 19.9 ms | 0.58 ms | 18.9 ms | 21.2 ms | 10.2 MiB | 338.1 M | 0.71× |
| `mstate/haskell` | 17.1 ms | 0.94 ms | 14.6 ms | 18.6 ms | 11.4 MiB | 48.4 M | 0.60× |
| `mstate/ocaml` | 11.3 ms | 0.69 ms | 10.6 ms | 15.3 ms | 4.8 MiB | 87.8 M | 0.40× |
| `mstate/koka` | 27.6 ms | 0.40 ms | 26.8 ms | 28.8 ms | 3.0 MiB | 801.6 M | 0.98× |
| `mstate/erlang` | 76.7 ms | 0.93 ms | 75.4 ms | 79.5 ms | 60.9 MiB | 1.55 G | 2.72× |
| `mstate/elixir` | 154.3 ms | 8.48 ms | 148.9 ms | 185.6 ms | 68.0 MiB | 2.50 G | 5.47× |
| `mstate/go` | 1.63 ms | 0.10 ms | 1.53 ms | 1.99 ms | 4.4 MiB | 18.3 M | 0.06× |

VM / native: 12.37×

Effect overhead (with handlers / direct style): VM 3.18×, native 20.84×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/mstate.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `mstate/flux` | 349.0 ms | 345.0 ms | 1.011× | 0.014 | slower | 0.9999× |
| `mstate/flux-direct` | 109.8 ms | 107.8 ms | 1.019× | 0.000 | slower | 1.0002× |
| `mstate/flux-native` | 28.2 ms | 27.3 ms | 1.035× | 0.000 | slower | 1.0016× |
| `mstate/flux-native-direct` | 1.35 ms | 1.33 ms | 1.021× | 0.012 | slower | 0.9999× |
| `mstate/rust` | 1.40 ms | 1.16 ms | 1.211× | 0.000 | slower | 1.0008× |
| `mstate/python` | 19.9 ms | 20.1 ms | 0.990× | 0.570 | within noise | 1.0002× |
| `mstate/haskell` | 17.1 ms | 17.3 ms | 0.987× | 0.165 | within noise | 1.0000× |
| `mstate/ocaml` | 11.3 ms | 11.2 ms | 1.003× | 0.296 | within noise | 1.0000× |
| `mstate/erlang` | 76.7 ms | 76.2 ms | 1.006× | 0.038 | slower | 1.0002× |
| `mstate/elixir` | 154.3 ms | 150.0 ms | 1.029× | 0.006 | slower | 1.0089× |
| `mstate/go` | 1.63 ms | 1.64 ms | 0.996× | 0.471 | within noise | 0.9992× |

Geomean of now / baseline: 1.026×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 44 | 44 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6174 | 6174 | +0.00% |
| `compiler_allocs` | 1992658 | 1992653 | +0.00% |
| `core_size` | 271 | 271 | +0.00% |
| `vm_allocs` | 10003025 | 10003025 | +0.00% |
| `vm_instructions` | 7401923 | 7401923 | +0.00% |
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

- Generated: 2026-12-05 18:05 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 6 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_ack/flux` | 127.2 ms | 1.08 ms | 125.0 ms | 130.2 ms | 19.0 MiB | 2.60 G | 31.30× |
| `rec_ack/flux-direct` | 108.4 ms | 0.83 ms | 106.6 ms | 109.9 ms | 18.8 MiB | 1.99 G | 26.68× |
| `rec_ack/flux-native` | 4.07 ms | 0.11 ms | 3.83 ms | 4.44 ms | 2.2 MiB | 82.1 M | 1.00× |
| `rec_ack/flux-native-direct` | 1.65 ms | 0.07 ms | 1.55 ms | 1.86 ms | 2.1 MiB | 17.1 M | 0.41× |
| `rec_ack/rust` | 1.55 ms | 0.06 ms | 1.44 ms | 1.73 ms | 2.0 MiB | 15.1 M | 0.38× |
| `rec_ack/python` | 22.4 ms | 0.45 ms | 21.6 ms | 23.4 ms | 10.6 MiB | 373.5 M | 5.50× |
| `rec_ack/haskell` | 16.6 ms | 0.37 ms | 15.0 ms | 17.0 ms | 11.3 MiB | 49.6 M | 4.09× |
| `rec_ack/ocaml` | 3.76 ms | 0.15 ms | 3.50 ms | 4.37 ms | 5.1 MiB | 57.0 M | 0.92× |
| `rec_ack/koka` | 4.05 ms | 0.08 ms | 3.90 ms | 4.31 ms | 3.1 MiB | 67.8 M | 1.00× |
| `rec_ack/erlang` | 78.1 ms | 2.95 ms | 75.0 ms | 89.2 ms | 61.0 MiB | 1.55 G | 19.22× |
| `rec_ack/elixir` | 151.6 ms | 2.25 ms | 148.1 ms | 156.7 ms | 68.1 MiB | 2.49 G | 37.30× |
| `rec_ack/go` | 2.07 ms | 0.11 ms | 1.91 ms | 2.56 ms | 4.5 MiB | 20.8 M | 0.51× |

VM / native: 31.30×

Effect overhead (with handlers / direct style): VM 1.17×, native 2.46×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_ack.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_ack/flux` | 127.2 ms | 125.4 ms | 1.015× | 0.000 | slower | 0.9999× |
| `rec_ack/flux-direct` | 108.4 ms | 107.0 ms | 1.014× | 0.000 | slower | 0.9999× |
| `rec_ack/flux-native` | 4.07 ms | 4.06 ms | 1.002× | 0.707 | within noise | 1.0001× |
| `rec_ack/flux-native-direct` | 1.65 ms | 1.67 ms | 0.993× | 0.383 | within noise | 0.9993× |
| `rec_ack/rust` | 1.55 ms | 1.54 ms | 1.007× | 0.476 | within noise | 1.0011× |
| `rec_ack/python` | 22.4 ms | 22.4 ms | 0.999× | 0.682 | within noise | 1.0000× |
| `rec_ack/haskell` | 16.6 ms | 17.0 ms | 0.981× | 0.161 | within noise | 1.0005× |
| `rec_ack/ocaml` | 3.76 ms | 3.87 ms | 0.971× | 0.100 | within noise | 1.0004× |
| `rec_ack/erlang` | 78.1 ms | 76.9 ms | 1.016× | 0.008 | slower | 1.0010× |
| `rec_ack/elixir` | 151.6 ms | 154.5 ms | 0.982× | 0.922 | within noise | 0.9984× |
| `rec_ack/go` | 2.07 ms | 2.06 ms | 1.006× | 0.657 | within noise | 0.9999× |

Geomean of now / baseline: 0.999×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 39 | 39 | +0.00% |
| `aether_dups` | 2 | 2 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6127 | 6127 | +0.00% |
| `compiler_allocs` | 1982558 | 1982570 | -0.00% |
| `core_size` | 274 | 274 | +0.00% |
| `vm_allocs` | 1463694 | 1463694 | +0.00% |
| `vm_instructions` | 3013186 | 3013186 | +0.00% |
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

- Generated: 2026-12-05 18:05 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 28 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_fib/flux` | 406.9 ms | 7.47 ms | 395.5 ms | 416.4 ms | 18.8 MiB | 11.20 G | 14.54× |
| `rec_fib/flux-direct` | 164.9 ms | 3.67 ms | 160.9 ms | 178.4 ms | 18.7 MiB | 3.68 G | 5.89× |
| `rec_fib/flux-native` | 28.0 ms | 0.66 ms | 27.0 ms | 29.9 ms | 2.1 MiB | 769.5 M | 1.00× |
| `rec_fib/flux-native-direct` | 2.21 ms | 0.10 ms | 2.07 ms | 2.60 ms | 2.1 MiB | 30.2 M | 0.08× |
| `rec_fib/rust` | 1.66 ms | 0.08 ms | 1.54 ms | 1.95 ms | 2.0 MiB | 23.3 M | 0.06× |
| `rec_fib/python` | 52.1 ms | 1.17 ms | 50.7 ms | 57.2 ms | 10.2 MiB | 1.24 G | 1.86× |
| `rec_fib/haskell` | 16.7 ms | 0.62 ms | 15.4 ms | 18.6 ms | 11.4 MiB | 65.9 M | 0.60× |
| `rec_fib/ocaml` | 10.1 ms | 0.77 ms | 9.57 ms | 14.7 ms | 4.8 MiB | 220.9 M | 0.36× |
| `rec_fib/koka` | 21.3 ms | 0.35 ms | 20.9 ms | 23.0 ms | 3.0 MiB | 604.9 M | 0.76× |
| `rec_fib/erlang` | 78.3 ms | 1.12 ms | 76.3 ms | 81.0 ms | 61.0 MiB | 1.57 G | 2.80× |
| `rec_fib/elixir` | 151.8 ms | 1.10 ms | 149.8 ms | 154.4 ms | 67.9 MiB | 2.52 G | 5.43× |
| `rec_fib/go` | 2.29 ms | 0.10 ms | 2.13 ms | 2.51 ms | 4.4 MiB | 33.9 M | 0.08× |

VM / native: 14.54×

Effect overhead (with handlers / direct style): VM 2.47×, native 12.66×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_fib.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_fib/flux` | 406.9 ms | 397.6 ms | 1.023× | 0.041 | slower | 0.9999× |
| `rec_fib/flux-direct` | 164.9 ms | 162.5 ms | 1.015× | 0.002 | slower | 1.0001× |
| `rec_fib/flux-native` | 28.0 ms | 27.1 ms | 1.031× | 0.000 | slower | 1.0002× |
| `rec_fib/flux-native-direct` | 2.21 ms | 2.18 ms | 1.016× | 0.050 | slower | 1.0001× |
| `rec_fib/rust` | 1.66 ms | 1.61 ms | 1.034× | 0.001 | slower | 1.0000× |
| `rec_fib/python` | 52.1 ms | 51.2 ms | 1.017× | 0.000 | slower | 1.0003× |
| `rec_fib/haskell` | 16.7 ms | 16.4 ms | 1.020× | 0.066 | within noise | 1.0039× |
| `rec_fib/ocaml` | 10.1 ms | 9.65 ms | 1.048× | 0.000 | slower | 1.0004× |
| `rec_fib/erlang` | 78.3 ms | 77.9 ms | 1.005× | 0.060 | within noise | 1.0003× |
| `rec_fib/elixir` | 151.8 ms | 150.1 ms | 1.011× | 0.001 | slower | 1.0019× |
| `rec_fib/go` | 2.29 ms | 2.41 ms | 0.951× | 0.000 | faster | 1.0007× |

Geomean of now / baseline: 1.015×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 42 | 42 | +0.00% |
| `aether_dups` | 1 | 1 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6122 | 6122 | +0.00% |
| `compiler_allocs` | 1983346 | 1983530 | -0.01% |
| `core_size` | 271 | 271 | +0.00% |
| `vm_allocs` | 15429812 | 15429812 | +0.00% |
| `vm_instructions` | 20056777 | 20056777 | +0.00% |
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

- Generated: 2026-12-05 18:06 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 25 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_tak/flux` | 576.9 ms | 3.32 ms | 572.8 ms | 581.6 ms | 18.8 MiB | 16.50 G | 13.24× |
| `rec_tak/flux-direct` | 261.1 ms | 2.47 ms | 258.4 ms | 267.4 ms | 18.8 MiB | 6.66 G | 5.99× |
| `rec_tak/flux-native` | 43.6 ms | 1.02 ms | 42.0 ms | 47.1 ms | 2.1 MiB | 1.16 G | 1.00× |
| `rec_tak/flux-native-direct` | 2.50 ms | 0.18 ms | 2.26 ms | 2.87 ms | 2.1 MiB | 46.5 M | 0.06× |
| `rec_tak/rust` | 2.17 ms | 0.07 ms | 2.07 ms | 2.35 ms | 2.0 MiB | 43.2 M | 0.05× |
| `rec_tak/python` | 83.4 ms | 0.77 ms | 82.2 ms | 85.7 ms | 10.2 MiB | 2.05 G | 1.91× |
| `rec_tak/haskell` | 16.2 ms | 0.61 ms | 14.1 ms | 17.3 ms | 11.4 MiB | 79.9 M | 0.37× |
| `rec_tak/ocaml` | 13.7 ms | 0.19 ms | 13.3 ms | 14.5 ms | 4.8 MiB | 306.1 M | 0.31× |
| `rec_tak/koka` | 29.2 ms | 0.70 ms | 28.5 ms | 33.0 ms | 3.0 MiB | 892.7 M | 0.67× |
| `rec_tak/erlang` | 81.1 ms | 3.24 ms | 77.9 ms | 95.8 ms | 61.1 MiB | 1.59 G | 1.86× |
| `rec_tak/elixir` | 153.4 ms | 2.43 ms | 150.2 ms | 158.3 ms | 67.7 MiB | 2.53 G | 3.52× |
| `rec_tak/go` | 3.06 ms | 0.18 ms | 2.69 ms | 3.55 ms | 4.4 MiB | 50.1 M | 0.07× |

VM / native: 13.24×

Effect overhead (with handlers / direct style): VM 2.21×, native 17.42×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_tak.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_tak/flux` | 576.9 ms | 562.6 ms | 1.025× | 0.012 | slower | 1.0000× |
| `rec_tak/flux-direct` | 261.1 ms | 257.7 ms | 1.013× | 0.005 | slower | 1.0002× |
| `rec_tak/flux-native` | 43.6 ms | 43.0 ms | 1.014× | 0.004 | slower | 1.0001× |
| `rec_tak/flux-native-direct` | 2.50 ms | 2.41 ms | 1.037× | 0.005 | slower | 1.0002× |
| `rec_tak/rust` | 2.17 ms | 2.17 ms | 1.001× | 0.992 | within noise | 1.0002× |
| `rec_tak/python` | 83.4 ms | 83.0 ms | 1.005× | 0.021 | slower | 1.0000× |
| `rec_tak/haskell` | 16.2 ms | 16.0 ms | 1.010× | 0.855 | within noise | 0.9976× |
| `rec_tak/ocaml` | 13.7 ms | 13.4 ms | 1.019× | 0.000 | slower | 1.0001× |
| `rec_tak/erlang` | 81.1 ms | 78.3 ms | 1.036× | 0.000 | slower | 0.9985× |
| `rec_tak/elixir` | 153.4 ms | 152.4 ms | 1.007× | 0.038 | slower | 0.9997× |
| `rec_tak/go` | 3.06 ms | 3.09 ms | 0.992× | 0.406 | within noise | 1.0002× |

Geomean of now / baseline: 1.014×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 46 | 46 | +0.00% |
| `aether_dups` | 7 | 7 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6191 | 6191 | +0.00% |
| `compiler_allocs` | 1988019 | 1988062 | -0.00% |
| `core_size` | 304 | 304 | +0.00% |
| `vm_allocs` | 21971994 | 21971994 | +0.00% |
| `vm_instructions` | 31786852 | 31786852 | +0.00% |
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

- Generated: 2026-12-05 18:06 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 16 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_motzkin/flux` | 498.8 ms | 6.53 ms | 494.7 ms | 510.2 ms | 18.9 MiB | 13.37 G | 17.34× |
| `rec_motzkin/flux-direct` | 284.9 ms | 3.60 ms | 281.5 ms | 293.5 ms | 18.8 MiB | 7.33 G | 9.90× |
| `rec_motzkin/flux-native` | 28.8 ms | 0.25 ms | 28.1 ms | 29.4 ms | 2.1 MiB | 778.2 M | 1.00× |
| `rec_motzkin/flux-native-direct` | 4.56 ms | 0.12 ms | 4.35 ms | 4.90 ms | 2.1 MiB | 106.7 M | 0.16× |
| `rec_motzkin/rust` | 1.85 ms | 0.10 ms | 1.72 ms | 2.11 ms | 2.0 MiB | 30.0 M | 0.06× |
| `rec_motzkin/python` | 86.0 ms | 2.33 ms | 83.6 ms | 97.0 ms | 10.2 MiB | 2.03 G | 2.99× |
| `rec_motzkin/haskell` | 16.5 ms | 0.40 ms | 15.8 ms | 18.6 ms | 11.4 MiB | 91.7 M | 0.57× |
| `rec_motzkin/ocaml` | 10.9 ms | 0.15 ms | 10.6 ms | 11.3 ms | 4.8 MiB | 234.0 M | 0.38× |
| `rec_motzkin/koka` | 22.7 ms | 0.13 ms | 22.4 ms | 23.0 ms | 3.0 MiB | 652.9 M | 0.79× |
| `rec_motzkin/erlang` | 78.7 ms | 0.75 ms | 77.3 ms | 80.6 ms | 60.9 MiB | 1.60 G | 2.73× |
| `rec_motzkin/elixir` | 152.3 ms | 1.07 ms | 150.6 ms | 154.2 ms | 67.7 MiB | 2.54 G | 5.29× |
| `rec_motzkin/go` | 2.84 ms | 0.13 ms | 2.60 ms | 3.17 ms | 4.5 MiB | 49.0 M | 0.10× |

VM / native: 17.34×

Effect overhead (with handlers / direct style): VM 1.75×, native 6.31×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_motzkin.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_motzkin/flux` | 498.8 ms | 489.0 ms | 1.020× | 0.008 | slower | 1.0000× |
| `rec_motzkin/flux-direct` | 284.9 ms | 280.4 ms | 1.016× | 0.007 | slower | 1.0000× |
| `rec_motzkin/flux-native` | 28.8 ms | 28.3 ms | 1.018× | 0.000 | slower | 1.0000× |
| `rec_motzkin/flux-native-direct` | 4.56 ms | 4.50 ms | 1.014× | 0.005 | slower | 1.0002× |
| `rec_motzkin/rust` | 1.85 ms | 1.81 ms | 1.024× | 0.014 | slower | 1.0000× |
| `rec_motzkin/python` | 86.0 ms | 84.7 ms | 1.016× | 0.000 | slower | 1.0001× |
| `rec_motzkin/haskell` | 16.5 ms | 15.9 ms | 1.034× | 0.000 | slower | 1.0004× |
| `rec_motzkin/ocaml` | 10.9 ms | 10.8 ms | 1.013× | 0.001 | slower | 1.0001× |
| `rec_motzkin/erlang` | 78.7 ms | 78.3 ms | 1.005× | 0.007 | slower | 0.9985× |
| `rec_motzkin/elixir` | 152.3 ms | 151.9 ms | 1.002× | 0.448 | within noise | 0.9994× |
| `rec_motzkin/go` | 2.84 ms | 2.87 ms | 0.990× | 0.229 | within noise | 1.0003× |

Geomean of now / baseline: 1.014×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 48 | 48 | +0.00% |
| `aether_dups` | 2 | 2 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6242 | 6242 | +0.00% |
| `compiler_allocs` | 1998796 | 1998766 | +0.00% |
| `core_size` | 371 | 371 | +0.00% |
| `vm_allocs` | 17596790 | 17596790 | +0.00% |
| `vm_instructions` | 25952365 | 25952365 | +0.00% |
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

- Generated: 2026-12-05 18:06 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 30000 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_sudan/flux` | 571.9 ms | 9.96 ms | 560.9 ms | 586.0 ms | 18.8 MiB | 16.78 G | 18.00× |
| `rec_sudan/flux-direct` | 332.5 ms | 4.99 ms | 324.5 ms | 340.7 ms | 18.8 MiB | 9.17 G | 10.47× |
| `rec_sudan/flux-native` | 31.8 ms | 0.35 ms | 30.7 ms | 32.6 ms | 2.1 MiB | 860.3 M | 1.00× |
| `rec_sudan/flux-native-direct` | 2.30 ms | 0.06 ms | 2.21 ms | 2.51 ms | 2.1 MiB | 42.4 M | 0.07× |
| `rec_sudan/rust` | 1.77 ms | 0.05 ms | 1.71 ms | 1.93 ms | 2.0 MiB | 33.8 M | 0.06× |
| `rec_sudan/python` | 120.3 ms | 1.35 ms | 117.4 ms | 123.1 ms | 10.2 MiB | 3.12 G | 3.79× |
| `rec_sudan/haskell` | 16.4 ms | 0.60 ms | 13.8 ms | 17.1 ms | 11.4 MiB | 77.3 M | 0.52× |
| `rec_sudan/ocaml` | 16.7 ms | 0.15 ms | 16.5 ms | 17.2 ms | 4.8 MiB | 238.6 M | 0.53× |
| `rec_sudan/koka` | 30.6 ms | 0.98 ms | 27.8 ms | 32.4 ms | 3.0 MiB | 645.6 M | 0.96× |
| `rec_sudan/erlang` | 79.1 ms | 0.81 ms | 77.2 ms | 80.7 ms | 61.0 MiB | 1.61 G | 2.49× |
| `rec_sudan/elixir` | 154.6 ms | 2.51 ms | 150.7 ms | 160.7 ms | 67.7 MiB | 2.54 G | 4.87× |
| `rec_sudan/go` | 3.12 ms | 0.17 ms | 2.88 ms | 3.57 ms | 4.4 MiB | 52.6 M | 0.10× |

VM / native: 18.00×

Effect overhead (with handlers / direct style): VM 1.72×, native 13.82×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_sudan.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_sudan/flux` | 571.9 ms | 566.4 ms | 1.010× | 0.403 | within noise | 0.9999× |
| `rec_sudan/flux-direct` | 332.5 ms | 326.8 ms | 1.018× | 0.017 | slower | 0.9998× |
| `rec_sudan/flux-native` | 31.8 ms | 31.2 ms | 1.020× | 0.000 | slower | 1.0001× |
| `rec_sudan/flux-native-direct` | 2.30 ms | 2.30 ms | 1.001× | 0.579 | within noise | 1.0002× |
| `rec_sudan/rust` | 1.77 ms | 1.96 ms | 0.904× | 0.000 | faster | 0.9998× |
| `rec_sudan/python` | 120.3 ms | 119.3 ms | 1.009× | 0.025 | slower | 1.0001× |
| `rec_sudan/haskell` | 16.4 ms | 16.0 ms | 1.026× | 0.000 | slower | 1.0003× |
| `rec_sudan/ocaml` | 16.7 ms | 16.7 ms | 1.005× | 0.011 | slower | 1.0001× |
| `rec_sudan/erlang` | 79.1 ms | 78.5 ms | 1.007× | 0.021 | slower | 0.9988× |
| `rec_sudan/elixir` | 154.6 ms | 151.7 ms | 1.019× | 0.000 | slower | 0.9947× |
| `rec_sudan/go` | 3.12 ms | 3.16 ms | 0.988× | 0.136 | within noise | 0.9993× |

Geomean of now / baseline: 1.000×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 41 | 41 | +0.00% |
| `aether_dups` | 3 | 3 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6168 | 6168 | +0.00% |
| `compiler_allocs` | 1987164 | 1987265 | -0.01% |
| `core_size` | 313 | 313 | +0.00% |
| `vm_allocs` | 17462978 | 17462978 | +0.00% |
| `vm_instructions` | 40531888 | 40531888 | +0.00% |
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

- Generated: 2026-12-05 18:07 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 10000 (smoke)
- Toolchains: flux 54cf6c9b; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; Koka 3.2.9, 05:24:29 Sep 18 2026 (ghc release version); erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_evenodd/flux` | 93.4 ms | 0.68 ms | 92.2 ms | 95.3 ms | 20.9 MiB | 1.50 G | 56.71× |
| `rec_evenodd/flux-direct` | 91.3 ms | 1.39 ms | 89.3 ms | 96.3 ms | 18.7 MiB | 1.44 G | 55.44× |
| `rec_evenodd/flux-native` | 1.65 ms | 0.09 ms | 1.52 ms | 1.91 ms | 2.9 MiB | 23.0 M | 1.00× |
| `rec_evenodd/flux-native-direct` | 1.52 ms | 0.52 ms | 1.20 ms | 3.49 ms | 2.1 MiB | 15.3 M | 0.92× |
| `rec_evenodd/rust` | 1.18 ms | 0.06 ms | 1.10 ms | 1.39 ms | 2.0 MiB | 13.9 M | 0.72× |
| `rec_evenodd/python` | 14.7 ms | 0.30 ms | 14.1 ms | 15.3 ms | 10.2 MiB | 175.1 M | 8.90× |
| `rec_evenodd/haskell` | 17.3 ms | 0.68 ms | 14.8 ms | 18.3 ms | 11.4 MiB | 47.7 M | 10.49× |
| `rec_evenodd/ocaml` | 2.10 ms | 0.34 ms | 1.80 ms | 3.17 ms | 6.2 MiB | 26.5 M | 1.28× |
| `rec_evenodd/koka` | 1.82 ms | 0.08 ms | 1.69 ms | 2.06 ms | 4.7 MiB | 22.7 M | 1.10× |
| `rec_evenodd/erlang` | 80.7 ms | 1.23 ms | 78.0 ms | 84.2 ms | 61.4 MiB | 1.62 G | 49.01× |
| `rec_evenodd/elixir` | 151.3 ms | 1.80 ms | 148.9 ms | 156.8 ms | 67.8 MiB | 2.48 G | 91.81× |
| `rec_evenodd/go` | 1.57 ms | 0.07 ms | 1.47 ms | 1.78 ms | 4.4 MiB | 17.8 M | 0.95× |

VM / native: 56.71×

Effect overhead (with handlers / direct style): VM 1.02×, native 1.09×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_evenodd.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_evenodd/flux` | 93.4 ms | 92.2 ms | 1.014× | 0.000 | slower | 1.0000× |
| `rec_evenodd/flux-direct` | 91.3 ms | 90.0 ms | 1.015× | 0.000 | slower | 1.0006× |
| `rec_evenodd/flux-native` | 1.65 ms | 1.61 ms | 1.024× | 0.021 | slower | 1.0005× |
| `rec_evenodd/flux-native-direct` | 1.52 ms | 1.24 ms | 1.227× | 0.000 | slower | 0.9997× |
| `rec_evenodd/rust` | 1.18 ms | 1.15 ms | 1.032× | 0.001 | slower | 1.0004× |
| `rec_evenodd/python` | 14.7 ms | 14.1 ms | 1.039× | 0.000 | slower | 1.0005× |
| `rec_evenodd/haskell` | 17.3 ms | 16.9 ms | 1.025× | 0.071 | within noise | 0.9981× |
| `rec_evenodd/ocaml` | 2.10 ms | 2.12 ms | 0.991× | 0.281 | within noise | 0.9999× |
| `rec_evenodd/erlang` | 80.7 ms | 79.3 ms | 1.018× | 0.000 | slower | 1.0047× |
| `rec_evenodd/elixir` | 151.3 ms | 150.8 ms | 1.003× | 0.013 | slower | 1.0011× |
| `rec_evenodd/go` | 1.57 ms | 1.58 ms | 0.995× | 0.796 | within noise | 1.0013× |

Geomean of now / baseline: 1.033×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 39 | 39 | +0.00% |
| `aether_dups` | 2 | 2 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6125 | 6125 | +0.00% |
| `compiler_allocs` | 1985276 | 1985131 | +0.01% |
| `core_size` | 263 | 263 | +0.00% |
| `vm_allocs` | 153003 | 153003 | +0.00% |
| `vm_instructions` | 241901 | 241901 | +0.00% |
<!-- rec-evenodd-report:end -->
