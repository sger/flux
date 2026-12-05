# Benchmarks

Benchmark sources are organized by language:

- `benchmarks/flux/`
- `benchmarks/elixir/`
- `benchmarks/erlang/`
- `benchmarks/go/`
- `benchmarks/haskell/`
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
- `qsort`: list/array restructuring and recursive partitioning
- `rbtree_del`: balanced-tree updates, deletion, and nested constructor matching
- `nbody`: float arithmetic, five planets stepped through their orbits
- `tak`: call overhead, from the Takeuchi function's deep non-tail recursion

Extended benchmarks:

- `rbtree_ck`: normalized red-black-tree construction baseline
- `rbtree`: insert-focused red-black-tree variant
- `rbtree2`: alternate red-black-tree variant with a different value shape
- `sfib`: a tail-recursive loop over 32-bit ints that wrap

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
| `rec_ack` | `n` in `ack(3, n)` | 6 | 7 |
| `rec_fib` | `n` in `fib(n)` | 28 | 31 |
| `rec_tak` | `n` in `tak(n, 20, 11)` | 25 | 28 |
| `rec_motzkin` | `n`, the Motzkin number's index | 16 | 18 |
| `rec_sudan` | times `S(2, 2, 2)` is computed | 30,000 | 200,000 |
| `rec_evenodd` | `n` in `even(n)` and `odd(n)` | 10,000 | 20,000 |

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

- Generated: 2026-11-25 09:50 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 48 (smoke)
- Toolchains: flux 2c0d4ca3; hyperfine 2.0.0; rustc 1.100.0 (0ef1bc386 2026-11-09); Python 3.9.6; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `qsort/flux` | 771.4 ms | 2.62 ms | 768.9 ms | 774.1 ms | 19.3 MiB | 20.66 G | 33.29× |
| `qsort/flux-native` | 23.2 ms | 0.56 ms | 22.2 ms | 25.8 ms | 2.2 MiB | 543.0 M | 1.00× |
| `qsort/rust` | 1.55 ms | 0.05 ms | 1.45 ms | 1.70 ms | 2.1 MiB | 18.9 M | 0.07× |
| `qsort/python` | 40.2 ms | 1.71 ms | 38.7 ms | 50.3 ms | 9.7 MiB | 780.8 M | 1.73× |
| `qsort/erlang` | 80.0 ms | 1.73 ms | 77.7 ms | 87.6 ms | 75.7 MiB | 1.56 G | 3.45× |
| `qsort/elixir` | 140.2 ms | 4.57 ms | 136.3 ms | 159.2 ms | 82.5 MiB | 2.46 G | 6.05× |
| `qsort/go` | 7.82 ms | 0.68 ms | 7.36 ms | 11.4 ms | 10.8 MiB | 135.3 M | 0.34× |

VM / native: 33.29×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 66 | – | – |
| `aether_dups` | 6 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 6871 | – | – |
| `compiler_allocs` | 2054042 | – | – |
| `core_size` | 727 | – | – |
| `vm_allocs` | 24707096 | – | – |
| `vm_instructions` | 32980006 | – | – |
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

- Generated: 2026-12-05 17:11 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000000 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `countdown/flux` | 1.276 s | 7.45 ms | 1.271 s | 1.285 s | 18.9 MiB | 35.07 G | 33.85× |
| `countdown/flux-direct` | 247.1 ms | 6.65 ms | 239.9 ms | 264.1 ms | 18.7 MiB | 6.53 G | 6.55× |
| `countdown/flux-native` | 37.7 ms | 1.82 ms | 35.6 ms | 46.6 ms | 2.1 MiB | 1.12 G | 1.00× |
| `countdown/flux-native-direct` | 2.60 ms | 0.37 ms | 2.12 ms | 4.02 ms | 2.1 MiB | 23.3 M | 0.07× |
| `countdown/rust` | 1.47 ms | 0.27 ms | 1.21 ms | 2.94 ms | 2.0 MiB | 13.9 M | 0.04× |
| `countdown/python` | 48.1 ms | 1.61 ms | 45.5 ms | 52.9 ms | 10.2 MiB | 1.27 G | 1.28× |
| `countdown/haskell` | 16.6 ms | 0.86 ms | 14.4 ms | 18.8 ms | 11.4 MiB | 53.7 M | 0.44× |
| `countdown/ocaml` | 48.5 ms | 2.31 ms | 45.8 ms | 60.2 ms | 4.8 MiB | 560.1 M | 1.29× |
| `countdown/erlang` | 79.7 ms | 3.42 ms | 75.8 ms | 91.0 ms | 60.9 MiB | 1.58 G | 2.11× |
| `countdown/elixir` | 151.6 ms | 1.61 ms | 149.6 ms | 156.3 ms | 67.5 MiB | 2.52 G | 4.02× |
| `countdown/go` | 2.09 ms | 0.09 ms | 1.92 ms | 2.30 ms | 4.4 MiB | 21.9 M | 0.06× |

VM / native: 33.85×

Effect overhead (with handlers / direct style): VM 5.16×, native 14.51×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 38 | – | – |
| `aether_dups` | 4 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 6114 | – | – |
| `compiler_allocs` | 1982366 | – | – |
| `core_size` | 239 | – | – |
| `vm_allocs` | 48002990 | – | – |
| `vm_instructions` | 40001902 | – | – |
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

- Generated: 2026-12-05 17:11 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000000 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `iterator/flux` | 1.252 s | 8.78 ms | 1.243 s | 1.260 s | 18.8 MiB | 35.68 G | 65.23× |
| `iterator/flux-direct` | 300.0 ms | 3.74 ms | 294.2 ms | 307.0 ms | 18.7 MiB | 8.38 G | 15.63× |
| `iterator/flux-native` | 19.2 ms | 0.34 ms | 18.3 ms | 20.0 ms | 2.1 MiB | 593.2 M | 1.00× |
| `iterator/flux-native-direct` | 1.73 ms | 0.06 ms | 1.58 ms | 1.87 ms | 2.1 MiB | 25.2 M | 0.09× |
| `iterator/rust` | 1.43 ms | 0.13 ms | 1.31 ms | 1.93 ms | 1.9 MiB | 16.3 M | 0.07× |
| `iterator/python` | 74.1 ms | 1.91 ms | 71.3 ms | 80.8 ms | 10.2 MiB | 2.02 G | 3.86× |
| `iterator/haskell` | 16.8 ms | 0.53 ms | 15.2 ms | 17.6 ms | 11.4 MiB | 57.6 M | 0.87× |
| `iterator/ocaml` | 27.1 ms | 0.47 ms | 26.5 ms | 28.3 ms | 4.8 MiB | 313.4 M | 1.41× |
| `iterator/erlang` | 78.2 ms | 0.64 ms | 77.0 ms | 79.4 ms | 61.0 MiB | 1.60 G | 4.08× |
| `iterator/elixir` | 150.7 ms | 1.09 ms | 148.7 ms | 152.6 ms | 67.9 MiB | 2.53 G | 7.85× |
| `iterator/go` | 2.09 ms | 0.10 ms | 1.94 ms | 2.41 ms | 4.4 MiB | 25.9 M | 0.11× |

VM / native: 65.23×

Effect overhead (with handlers / direct style): VM 4.17×, native 11.10×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 38 | – | – |
| `aether_dups` | 3 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 6169 | – | – |
| `compiler_allocs` | 1985306 | – | – |
| `core_size` | 269 | – | – |
| `vm_allocs` | 52003060 | – | – |
| `vm_instructions` | 34001942 | – | – |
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

- Generated: 2026-12-05 17:12 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000000 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `counter/flux` | 1.328 s | 6.77 ms | 1.323 s | 1.336 s | 18.8 MiB | 36.81 G | 36.29× |
| `counter/flux-direct` | 287.4 ms | 5.79 ms | 278.3 ms | 298.2 ms | 18.8 MiB | 7.89 G | 7.85× |
| `counter/flux-native` | 36.6 ms | 0.59 ms | 34.4 ms | 38.0 ms | 2.1 MiB | 1.13 G | 1.00× |
| `counter/flux-native-direct` | 2.13 ms | 0.06 ms | 2.03 ms | 2.28 ms | 2.1 MiB | 25.2 M | 0.06× |
| `counter/rust` | 1.17 ms | 0.06 ms | 1.08 ms | 1.34 ms | 2.0 MiB | 13.9 M | 0.03× |
| `counter/python` | 70.8 ms | 1.41 ms | 68.1 ms | 74.4 ms | 10.2 MiB | 1.92 G | 1.93× |
| `counter/haskell` | 17.0 ms | 0.91 ms | 14.2 ms | 18.2 ms | 11.4 MiB | 55.9 M | 0.46× |
| `counter/ocaml` | 46.8 ms | 0.37 ms | 46.3 ms | 48.7 ms | 4.8 MiB | 563.6 M | 1.28× |
| `counter/erlang` | 78.2 ms | 1.09 ms | 76.3 ms | 80.9 ms | 61.0 MiB | 1.59 G | 2.14× |
| `counter/elixir` | 150.8 ms | 0.82 ms | 148.6 ms | 152.0 ms | 67.6 MiB | 2.52 G | 4.12× |
| `counter/go` | 2.06 ms | 0.10 ms | 1.88 ms | 2.35 ms | 4.4 MiB | 23.9 M | 0.06× |

VM / native: 36.29×

Effect overhead (with handlers / direct style): VM 4.62×, native 17.21×

No baseline for macos-aarch64 yet: record one with --save-baseline.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | – | – |
| `aether_drops` | 38 | – | – |
| `aether_dups` | 4 | – | – |
| `aether_reuses` | 0 | – | – |
| `bytecode_bytes` | 6127 | – | – |
| `compiler_allocs` | 1983829 | – | – |
| `core_size` | 254 | – | – |
| `vm_allocs` | 48002993 | – | – |
| `vm_instructions` | 44001905 | – | – |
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

- Generated: 2026-12-05 17:12 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 17 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `generator/flux` | 1.092 s | 14.1 ms | 1.082 s | 1.108 s | 19.0 MiB | 30.54 G | 88.46× |
| `generator/flux-direct` | 172.3 ms | 1.44 ms | 170.1 ms | 175.2 ms | 18.8 MiB | 3.82 G | 13.96× |
| `generator/flux-native` | 12.3 ms | 0.17 ms | 12.1 ms | 12.8 ms | 2.1 MiB | 311.5 M | 1.00× |
| `generator/flux-native-direct` | 1.65 ms | 0.06 ms | 1.56 ms | 1.95 ms | 2.1 MiB | 26.1 M | 0.13× |
| `generator/rust` | 1.28 ms | 0.07 ms | 1.20 ms | 1.58 ms | 2.0 MiB | 15.8 M | 0.10× |
| `generator/python` | 23.8 ms | 0.45 ms | 22.6 ms | 24.8 ms | 10.2 MiB | 422.9 M | 1.93× |
| `generator/haskell` | 16.7 ms | 0.81 ms | 13.9 ms | 18.0 ms | 11.4 MiB | 56.7 M | 1.35× |
| `generator/ocaml` | 4.92 ms | 0.45 ms | 4.61 ms | 7.01 ms | 4.8 MiB | 45.1 M | 0.40× |
| `generator/erlang` | 76.5 ms | 0.82 ms | 74.7 ms | 78.4 ms | 60.9 MiB | 1.55 G | 6.20× |
| `generator/elixir` | 149.6 ms | 1.45 ms | 148.0 ms | 153.2 ms | 67.7 MiB | 2.49 G | 12.12× |
| `generator/go` | 1.76 ms | 0.09 ms | 1.64 ms | 2.16 ms | 4.4 MiB | 21.6 M | 0.14× |

VM / native: 88.46×

Effect overhead (with handlers / direct style): VM 6.34×, native 7.47×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/generator.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `generator/flux` | 1.092 s | 1.152 s | 0.948× | 0.081 | within noise | 0.9807× |
| `generator/flux-direct` | 172.3 ms | 180.4 ms | 0.955× | 0.000 | faster | 0.9882× |
| `generator/flux-native` | 12.3 ms | 15.9 ms | 0.778× | 0.000 | faster | 0.8108× |
| `generator/flux-native-direct` | 1.65 ms | 1.65 ms | 1.001× | 0.632 | within noise | 1.0165× |
| `generator/rust` | 1.28 ms | 1.24 ms | 1.033× | 0.000 | slower | 1.0274× |
| `generator/python` | 23.8 ms | 23.8 ms | 1.001× | 0.992 | within noise | 0.9956× |
| `generator/haskell` | 16.7 ms | 16.3 ms | 1.023× | 0.004 | slower | 1.0082× |
| `generator/ocaml` | 4.92 ms | 4.94 ms | 0.997× | 0.350 | within noise | 1.0108× |
| `generator/erlang` | 76.5 ms | 73.3 ms | 1.044× | 0.000 | slower | 1.0316× |
| `generator/elixir` | 149.6 ms | 130.9 ms | 1.143× | 0.000 | slower | 1.0364× |
| `generator/go` | 1.76 ms | 1.72 ms | 1.026× | 0.002 | slower | 1.0225× |

Geomean of now / baseline: 0.991×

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
| `compiler_allocs` | 2001585 | 2001192 | +0.02% |
| `core_size` | 311 | 311 | +0.00% |
| `vm_allocs` | 62367542 | 62458526 | -0.15% |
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

- Generated: 2026-12-05 17:12 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `triples/flux` | 1.383 s | 5.30 ms | 1.379 s | 1.389 s | 19.1 MiB | 36.74 G | 10.88× |
| `triples/flux-direct` | 307.5 ms | 2.72 ms | 304.0 ms | 312.4 ms | 18.9 MiB | 8.16 G | 2.42× |
| `triples/flux-native` | 127.1 ms | 1.01 ms | 124.9 ms | 129.6 ms | 2.2 MiB | 3.50 G | 1.00× |
| `triples/flux-native-direct` | 1.68 ms | 0.08 ms | 1.57 ms | 1.94 ms | 2.1 MiB | 24.8 M | 0.01× |
| `triples/rust` | 1.65 ms | 0.07 ms | 1.54 ms | 1.90 ms | 2.0 MiB | 23.3 M | 0.01× |
| `triples/python` | 46.6 ms | 0.96 ms | 44.7 ms | 49.1 ms | 10.2 MiB | 1.20 G | 0.37× |
| `triples/haskell` | 16.5 ms | 0.53 ms | 14.6 ms | 17.3 ms | 11.4 MiB | 60.7 M | 0.13× |
| `triples/ocaml` | 2.23 ms | 0.28 ms | 1.98 ms | 3.27 ms | 2.6 MiB | 40.7 M | 0.02× |
| `triples/erlang` | 79.1 ms | 3.10 ms | 75.3 ms | 91.2 ms | 61.0 MiB | 1.59 G | 0.62× |
| `triples/elixir` | 150.8 ms | 0.93 ms | 149.1 ms | 153.3 ms | 67.8 MiB | 2.54 G | 1.19× |
| `triples/go` | 2.36 ms | 0.10 ms | 2.17 ms | 2.64 ms | 4.4 MiB | 38.0 M | 0.02× |

VM / native: 10.88×

Effect overhead (with handlers / direct style): VM 4.50×, native 75.71×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/triples.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `triples/flux` | 1.383 s | 1.404 s | 0.985× | 0.081 | within noise | 1.0091× |
| `triples/flux-direct` | 307.5 ms | 326.2 ms | 0.943× | 0.000 | faster | 0.9631× |
| `triples/flux-native` | 127.1 ms | 121.3 ms | 1.048× | 0.000 | slower | 1.1372× |
| `triples/flux-native-direct` | 1.68 ms | 1.65 ms | 1.016× | 0.160 | within noise | 1.0185× |
| `triples/rust` | 1.65 ms | 1.65 ms | 0.996× | 0.871 | within noise | 1.0192× |
| `triples/python` | 46.6 ms | 47.4 ms | 0.983× | 0.000 | faster | 0.9984× |
| `triples/haskell` | 16.5 ms | 16.5 ms | 1.003× | 0.073 | within noise | 1.0073× |
| `triples/ocaml` | 2.23 ms | 2.23 ms | 1.001× | 0.997 | within noise | 1.0117× |
| `triples/erlang` | 79.1 ms | 75.0 ms | 1.056× | 0.000 | slower | 1.0279× |
| `triples/elixir` | 150.8 ms | 133.6 ms | 1.129× | 0.000 | slower | 1.0344× |
| `triples/go` | 2.36 ms | 2.30 ms | 1.024× | 0.011 | slower | 1.0130× |

Geomean of now / baseline: 1.016×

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
| `compiler_allocs` | 1994814 | 1994296 | +0.03% |
| `core_size` | 344 | 344 | +0.00% |
| `vm_allocs` | 36041563 | 36041570 | -0.00% |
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

- Generated: 2026-12-05 17:13 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 11 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `tree_explore/flux` | 953.7 ms | 6.88 ms | 949.4 ms | 961.6 ms | 19.8 MiB | 26.21 G | 141.83× |
| `tree_explore/flux-direct` | 661.8 ms | 4.82 ms | 657.5 ms | 668.2 ms | 19.8 MiB | 19.33 G | 98.43× |
| `tree_explore/flux-native` | 6.72 ms | 0.14 ms | 6.47 ms | 7.19 ms | 2.2 MiB | 156.9 M | 1.00× |
| `tree_explore/flux-native-direct` | 3.64 ms | 0.07 ms | 3.53 ms | 3.84 ms | 2.2 MiB | 60.4 M | 0.54× |
| `tree_explore/rust` | 1.98 ms | 0.06 ms | 1.87 ms | 2.13 ms | 2.2 MiB | 40.1 M | 0.29× |
| `tree_explore/python` | 41.1 ms | 0.50 ms | 40.1 ms | 42.8 ms | 10.6 MiB | 907.7 M | 6.11× |
| `tree_explore/haskell` | 15.8 ms | 0.37 ms | 14.5 ms | 16.4 ms | 11.4 MiB | 104.7 M | 2.35× |
| `tree_explore/ocaml` | 2.35 ms | 0.10 ms | 2.20 ms | 2.74 ms | 5.0 MiB | 43.0 M | 0.35× |
| `tree_explore/erlang` | 77.5 ms | 0.85 ms | 75.9 ms | 79.7 ms | 61.1 MiB | 1.58 G | 11.53× |
| `tree_explore/elixir` | 151.9 ms | 1.14 ms | 150.0 ms | 154.5 ms | 67.9 MiB | 2.54 G | 22.59× |
| `tree_explore/go` | 2.14 ms | 0.12 ms | 1.93 ms | 2.51 ms | 6.5 MiB | 31.9 M | 0.32× |

VM / native: 141.83×

Effect overhead (with handlers / direct style): VM 1.44×, native 1.85×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/tree_explore.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `tree_explore/flux` | 953.7 ms | 990.9 ms | 0.962× | 0.081 | within noise | 0.9814× |
| `tree_explore/flux-direct` | 661.8 ms | 704.3 ms | 0.940× | 0.030 | faster | 0.9780× |
| `tree_explore/flux-native` | 6.72 ms | 17.1 ms | 0.394× | 0.000 | faster | 0.3644× |
| `tree_explore/flux-native-direct` | 3.64 ms | 3.64 ms | 1.001× | 0.679 | within noise | 1.0061× |
| `tree_explore/rust` | 1.98 ms | 1.92 ms | 1.031× | 0.000 | slower | 1.0109× |
| `tree_explore/python` | 41.1 ms | 40.7 ms | 1.010× | 0.001 | slower | 0.9975× |
| `tree_explore/haskell` | 15.8 ms | 16.0 ms | 0.988× | 0.000 | faster | 1.0042× |
| `tree_explore/ocaml` | 2.35 ms | 2.29 ms | 1.025× | 0.001 | slower | 1.0116× |
| `tree_explore/erlang` | 77.5 ms | 74.7 ms | 1.037× | 0.000 | slower | 1.0305× |
| `tree_explore/elixir` | 151.9 ms | 132.8 ms | 1.143× | 0.000 | slower | 1.0357× |
| `tree_explore/go` | 2.14 ms | 2.15 ms | 0.996× | 0.467 | within noise | 1.0132× |

Geomean of now / baseline: 0.929×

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
| `compiler_allocs` | 2019838 | 2019562 | +0.01% |
| `core_size` | 437 | 437 | +0.00% |
| `vm_allocs` | 43250930 | 43250946 | -0.00% |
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

- Generated: 2026-12-05 17:13 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 1500 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `parsing_dollars/flux` | 989.3 ms | 9.10 ms | 981.8 ms | 999.4 ms | 19.1 MiB | 29.31 G | 22.72× |
| `parsing_dollars/flux-direct` | 360.5 ms | 3.81 ms | 354.9 ms | 367.8 ms | 18.8 MiB | 10.41 G | 8.28× |
| `parsing_dollars/flux-native` | 43.5 ms | 0.97 ms | 41.8 ms | 46.8 ms | 2.0 MiB | 1.28 G | 1.00× |
| `parsing_dollars/flux-native-direct` | 2.31 ms | 0.07 ms | 2.20 ms | 2.47 ms | 2.1 MiB | 33.2 M | 0.05× |
| `parsing_dollars/rust` | 1.16 ms | 0.07 ms | 1.05 ms | 1.33 ms | 1.9 MiB | 13.8 M | 0.03× |
| `parsing_dollars/python` | 62.3 ms | 2.31 ms | 56.9 ms | 68.0 ms | 10.2 MiB | 1.58 G | 1.43× |
| `parsing_dollars/haskell` | 16.7 ms | 0.71 ms | 14.1 ms | 17.6 ms | 11.4 MiB | 54.4 M | 0.38× |
| `parsing_dollars/ocaml` | 15.9 ms | 0.44 ms | 15.6 ms | 18.8 ms | 4.9 MiB | 188.7 M | 0.37× |
| `parsing_dollars/erlang` | 77.7 ms | 1.29 ms | 75.1 ms | 81.5 ms | 61.0 MiB | 1.59 G | 1.78× |
| `parsing_dollars/elixir` | 150.8 ms | 1.19 ms | 148.2 ms | 152.8 ms | 67.9 MiB | 2.53 G | 3.46× |
| `parsing_dollars/go` | 2.22 ms | 0.11 ms | 2.04 ms | 2.59 ms | 4.4 MiB | 34.9 M | 0.05× |

VM / native: 22.72×

Effect overhead (with handlers / direct style): VM 2.74×, native 18.87×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/parsing_dollars.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `parsing_dollars/flux` | 989.3 ms | 1.045 s | 0.947× | 0.081 | within noise | 0.9756× |
| `parsing_dollars/flux-direct` | 360.5 ms | 388.9 ms | 0.927× | 0.001 | faster | 0.9350× |
| `parsing_dollars/flux-native` | 43.5 ms | 52.7 ms | 0.827× | 0.000 | faster | 0.8652× |
| `parsing_dollars/flux-native-direct` | 2.31 ms | 2.30 ms | 1.003× | 0.692 | within noise | 1.0132× |
| `parsing_dollars/rust` | 1.16 ms | 1.13 ms | 1.025× | 0.025 | slower | 1.0313× |
| `parsing_dollars/python` | 62.3 ms | 63.5 ms | 0.981× | 0.018 | faster | 0.9987× |
| `parsing_dollars/haskell` | 16.7 ms | 16.5 ms | 1.014× | 0.015 | slower | 1.0081× |
| `parsing_dollars/ocaml` | 15.9 ms | 16.2 ms | 0.983× | 0.000 | faster | 1.0026× |
| `parsing_dollars/erlang` | 77.7 ms | 75.1 ms | 1.035× | 0.000 | slower | 1.0312× |
| `parsing_dollars/elixir` | 150.8 ms | 132.6 ms | 1.137× | 0.000 | slower | 1.0373× |
| `parsing_dollars/go` | 2.22 ms | 2.19 ms | 1.013× | 0.167 | within noise | 1.0137× |

Geomean of now / baseline: 0.987×

p is the Mann–Whitney U test on every run's time. Below 0.05 the change is unlikely to be noise; with fewer than 4 runs a side it cannot get there. Instructions vary far less than time, so a change there is a better sign than one in time.

### VM counts

From `flux --metrics` on the VM case. They are the same on every run of the same compiler.

| Count | Now | Baseline | Change |
|:---|---:|---:|---:|
| `aether_allocs` | 0 | 0 | 0 |
| `aether_drops` | 40 | 40 | +0.00% |
| `aether_dups` | 4 | 4 | +0.00% |
| `aether_reuses` | 0 | 0 | 0 |
| `bytecode_bytes` | 6411 | 6411 | +0.00% |
| `compiler_allocs` | 2001958 | 2001410 | +0.03% |
| `core_size` | 353 | 353 | +0.00% |
| `vm_allocs` | 41781979 | 41781987 | -0.00% |
| `vm_instructions` | 42854035 | 42854035 | +0.00% |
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

- Generated: 2026-12-05 17:13 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 33 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `fibonacci_recursive/flux` | 1.066 s | 14.1 ms | 1.051 s | 1.079 s | 18.7 MiB | 32.72 G | 75.85× |
| `fibonacci_recursive/flux-native` | 14.0 ms | 0.52 ms | 13.3 ms | 15.7 ms | 2.1 MiB | 214.9 M | 1.00× |
| `fibonacci_recursive/rust` | 6.21 ms | 0.24 ms | 5.83 ms | 6.74 ms | 2.0 MiB | 113.0 M | 0.44× |
| `fibonacci_recursive/python` | 468.1 ms | 1.41 ms | 466.3 ms | 469.7 ms | 10.2 MiB | 13.90 G | 33.31× |
| `fibonacci_recursive/haskell` | 19.7 ms | 5.87 ms | 15.6 ms | 28.8 ms | 11.4 MiB | 252.2 M | 1.40× |
| `fibonacci_recursive/ocaml` | 10.4 ms | 0.88 ms | 9.47 ms | 13.2 ms | 2.7 MiB | 236.1 M | 0.74× |
| `fibonacci_recursive/erlang` | 90.9 ms | 7.09 ms | 85.1 ms | 114.8 ms | 61.0 MiB | 1.88 G | 6.47× |
| `fibonacci_recursive/elixir` | 161.2 ms | 2.92 ms | 158.6 ms | 171.8 ms | 67.8 MiB | 2.82 G | 11.47× |
| `fibonacci_recursive/go` | 9.89 ms | 0.40 ms | 9.18 ms | 10.4 ms | 4.4 MiB | 207.9 M | 0.70× |

VM / native: 75.85×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/fibonacci_recursive.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `fibonacci_recursive/flux` | 1.066 s | 1.071 s | 0.995× | 1.000 | within noise | 0.9584× |
| `fibonacci_recursive/flux-native` | 14.0 ms | 13.8 ms | 1.019× | 0.026 | slower | 1.0022× |
| `fibonacci_recursive/rust` | 6.21 ms | 6.17 ms | 1.007× | 0.448 | within noise | 1.0038× |
| `fibonacci_recursive/python` | 468.1 ms | 463.3 ms | 1.010× | 0.066 | within noise | 0.9998× |
| `fibonacci_recursive/haskell` | 19.7 ms | 21.8 ms | 0.903× | 0.001 | faster | 1.0017× |
| `fibonacci_recursive/ocaml` | 10.4 ms | 10.1 ms | 1.028× | 0.232 | within noise | 1.0022× |
| `fibonacci_recursive/erlang` | 90.9 ms | 84.4 ms | 1.077× | 0.000 | slower | 1.0243× |
| `fibonacci_recursive/elixir` | 161.2 ms | 143.4 ms | 1.124× | 0.000 | slower | 1.0338× |
| `fibonacci_recursive/go` | 9.89 ms | 9.89 ms | 1.000× | 0.828 | within noise | 1.0022× |

Geomean of now / baseline: 1.016×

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
| `compiler_allocs` | 1979531 | 1979086 | +0.02% |
| `core_size` | 251 | 251 | +0.00% |
| `vm_allocs` | 2972 | 2977 | -0.17% |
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

- Generated: 2026-12-05 17:14 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 2000 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `product_early/flux` | 897.7 ms | 7.90 ms | 888.8 ms | 903.9 ms | 19.2 MiB | 26.73 G | 28.53× |
| `product_early/flux-direct` | 937.3 ms | 6.95 ms | 932.2 ms | 945.2 ms | 19.1 MiB | 28.07 G | 29.79× |
| `product_early/flux-native` | 31.5 ms | 0.55 ms | 30.5 ms | 33.1 ms | 2.2 MiB | 625.0 M | 1.00× |
| `product_early/flux-native-direct` | 2.66 ms | 0.11 ms | 2.25 ms | 2.99 ms | 2.1 MiB | 27.3 M | 0.08× |
| `product_early/rust` | 1.17 ms | 0.06 ms | 1.10 ms | 1.45 ms | 2.0 MiB | 14.3 M | 0.04× |
| `product_early/python` | 132.3 ms | 2.07 ms | 128.2 ms | 135.6 ms | 11.2 MiB | 2.86 G | 4.21× |
| `product_early/haskell` | 15.6 ms | 0.59 ms | 13.7 ms | 16.2 ms | 11.4 MiB | 137.8 M | 0.50× |
| `product_early/ocaml` | 5.78 ms | 0.15 ms | 5.53 ms | 6.22 ms | 44.6 MiB | 73.4 M | 0.18× |
| `product_early/erlang` | 86.8 ms | 2.08 ms | 84.3 ms | 97.1 ms | 60.9 MiB | 1.62 G | 2.76× |
| `product_early/elixir` | 159.9 ms | 0.93 ms | 158.2 ms | 162.2 ms | 67.8 MiB | 2.55 G | 5.08× |
| `product_early/go` | 7.58 ms | 0.17 ms | 6.99 ms | 7.88 ms | 4.5 MiB | 45.2 M | 0.24× |

VM / native: 28.53×

Effect overhead (with handlers / direct style): VM 0.96×, native 11.82×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/product_early.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `product_early/flux` | 897.7 ms | 909.9 ms | 0.987× | 0.383 | within noise | 0.9689× |
| `product_early/flux-direct` | 937.3 ms | 936.6 ms | 1.001× | 0.663 | within noise | 0.9738× |
| `product_early/flux-native` | 31.5 ms | 33.2 ms | 0.947× | 0.000 | faster | 0.9163× |
| `product_early/flux-native-direct` | 2.66 ms | 2.87 ms | 0.929× | 0.122 | within noise | 1.0150× |
| `product_early/rust` | 1.17 ms | 1.17 ms | 1.003× | 0.173 | within noise | 1.0316× |
| `product_early/python` | 132.3 ms | 137.6 ms | 0.961× | 0.014 | faster | 0.9988× |
| `product_early/haskell` | 15.6 ms | 16.1 ms | 0.969× | 0.000 | faster | 1.0025× |
| `product_early/ocaml` | 5.78 ms | 6.43 ms | 0.899× | 0.000 | faster | 0.9830× |
| `product_early/erlang` | 86.8 ms | 84.8 ms | 1.024× | 0.000 | slower | 1.0285× |
| `product_early/elixir` | 159.9 ms | 142.1 ms | 1.126× | 0.000 | slower | 1.0288× |
| `product_early/go` | 7.58 ms | 7.73 ms | 0.981× | 0.459 | within noise | 1.0097× |

Geomean of now / baseline: 0.983×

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
| `compiler_allocs` | 1992312 | 1991749 | +0.03% |
| `core_size` | 310 | 310 | +0.00% |
| `vm_allocs` | 40071997 | 40074002 | -0.01% |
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

- Generated: 2026-12-05 17:14 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 400 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `resume_nontail/flux` | 481.4 ms | 4.18 ms | 476.4 ms | 486.6 ms | 18.9 MiB | 13.29 G | 21.35× |
| `resume_nontail/flux-direct` | 310.1 ms | 2.14 ms | 307.7 ms | 313.7 ms | 18.9 MiB | 8.40 G | 13.76× |
| `resume_nontail/flux-native` | 22.5 ms | 0.40 ms | 21.9 ms | 24.0 ms | 2.2 MiB | 475.0 M | 1.00× |
| `resume_nontail/flux-native-direct` | 3.74 ms | 0.11 ms | 3.53 ms | 4.06 ms | 2.1 MiB | 32.4 M | 0.17× |
| `resume_nontail/rust` | 3.04 ms | 0.07 ms | 2.92 ms | 3.21 ms | 2.0 MiB | 24.7 M | 0.13× |
| `resume_nontail/python` | 63.0 ms | 2.23 ms | 60.7 ms | 74.2 ms | 10.6 MiB | 1.43 G | 2.80× |
| `resume_nontail/haskell` | 16.1 ms | 0.66 ms | 13.8 ms | 17.3 ms | 11.4 MiB | 62.8 M | 0.71× |
| `resume_nontail/ocaml` | 10.0 ms | 0.25 ms | 9.65 ms | 10.7 ms | 4.9 MiB | 91.8 M | 0.44× |
| `resume_nontail/erlang` | 79.9 ms | 2.30 ms | 77.3 ms | 87.2 ms | 60.9 MiB | 1.59 G | 3.54× |
| `resume_nontail/elixir` | 170.2 ms | 15.3 ms | 152.1 ms | 204.0 ms | 68.1 MiB | 2.53 G | 7.55× |
| `resume_nontail/go` | 3.89 ms | 0.39 ms | 3.44 ms | 5.00 ms | 4.5 MiB | 30.2 M | 0.17× |

VM / native: 21.35×

Effect overhead (with handlers / direct style): VM 1.55×, native 6.02×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/resume_nontail.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `resume_nontail/flux` | 481.4 ms | 737.4 ms | 0.653× | 0.014 | faster | 0.6134× |
| `resume_nontail/flux-direct` | 310.1 ms | 310.6 ms | 0.998× | 0.860 | within noise | 0.9713× |
| `resume_nontail/flux-native` | 22.5 ms | 462.5 ms | 0.049× | 0.000 | faster | 0.0388× |
| `resume_nontail/flux-native-direct` | 3.74 ms | 3.79 ms | 0.988× | 0.422 | within noise | 1.0136× |
| `resume_nontail/rust` | 3.04 ms | 3.01 ms | 1.010× | 0.043 | slower | 1.0177× |
| `resume_nontail/python` | 63.0 ms | 62.7 ms | 1.005× | 0.835 | within noise | 0.9984× |
| `resume_nontail/haskell` | 16.1 ms | 16.6 ms | 0.967× | 0.000 | faster | 1.0098× |
| `resume_nontail/ocaml` | 10.0 ms | 10.1 ms | 0.995× | 0.031 | faster | 1.0051× |
| `resume_nontail/erlang` | 79.9 ms | 76.3 ms | 1.047× | 0.000 | slower | 1.0273× |
| `resume_nontail/elixir` | 170.2 ms | 133.8 ms | 1.272× | 0.000 | slower | 1.0377× |
| `resume_nontail/go` | 3.89 ms | 3.71 ms | 1.048× | 0.029 | slower | 1.0173× |

Geomean of now / baseline: 0.751×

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
| `compiler_allocs` | 1991862 | 1991438 | +0.02% |
| `core_size` | 307 | 307 | +0.00% |
| `vm_allocs` | 16416997 | 33217983 | -50.58% |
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

- Generated: 2026-12-05 17:15 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 10 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `nqueens_choice/flux` | 1.049 s | 15.0 ms | 1.037 s | 1.065 s | 19.1 MiB | 28.26 G | 58.95× |
| `nqueens_choice/flux-direct` | 753.5 ms | 1.95 ms | 752.0 ms | 755.7 ms | 18.7 MiB | 21.57 G | 42.36× |
| `nqueens_choice/flux-native` | 17.8 ms | 0.41 ms | 17.2 ms | 19.7 ms | 2.0 MiB | 462.3 M | 1.00× |
| `nqueens_choice/flux-native-direct` | 3.37 ms | 0.11 ms | 3.18 ms | 3.66 ms | 2.1 MiB | 45.0 M | 0.19× |
| `nqueens_choice/rust` | 3.35 ms | 0.09 ms | 3.16 ms | 3.63 ms | 2.0 MiB | 42.3 M | 0.19× |
| `nqueens_choice/python` | 73.5 ms | 1.64 ms | 70.4 ms | 78.2 ms | 10.2 MiB | 1.88 G | 4.13× |
| `nqueens_choice/haskell` | 15.8 ms | 0.61 ms | 13.5 ms | 17.1 ms | 11.4 MiB | 102.5 M | 0.89× |
| `nqueens_choice/ocaml` | 3.87 ms | 0.22 ms | 3.56 ms | 4.51 ms | 3.5 MiB | 48.6 M | 0.22× |
| `nqueens_choice/erlang` | 79.2 ms | 1.30 ms | 77.0 ms | 84.0 ms | 60.9 MiB | 1.60 G | 4.45× |
| `nqueens_choice/elixir` | 157.5 ms | 8.50 ms | 150.0 ms | 182.9 ms | 68.0 MiB | 2.55 G | 8.86× |
| `nqueens_choice/go` | 3.86 ms | 0.20 ms | 3.58 ms | 4.42 ms | 5.0 MiB | 39.2 M | 0.22× |

VM / native: 58.95×

Effect overhead (with handlers / direct style): VM 1.39×, native 5.28×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/nqueens_choice.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `nqueens_choice/flux` | 1.049 s | 1.293 s | 0.811× | 0.081 | within noise | 0.7603× |
| `nqueens_choice/flux-direct` | 753.5 ms | 754.2 ms | 0.999× | 0.663 | within noise | 0.9698× |
| `nqueens_choice/flux-native` | 17.8 ms | 21.2 ms | 0.838× | 0.000 | faster | 0.8619× |
| `nqueens_choice/flux-native-direct` | 3.37 ms | 3.34 ms | 1.009× | 0.173 | within noise | 1.0080× |
| `nqueens_choice/rust` | 3.35 ms | 3.32 ms | 1.008× | 0.147 | within noise | 1.0101× |
| `nqueens_choice/python` | 73.5 ms | 74.6 ms | 0.985× | 0.001 | faster | 0.9987× |
| `nqueens_choice/haskell` | 15.8 ms | 15.8 ms | 1.000× | 0.314 | within noise | 1.0041× |
| `nqueens_choice/ocaml` | 3.87 ms | 3.84 ms | 1.009× | 0.860 | within noise | 1.0105× |
| `nqueens_choice/erlang` | 79.2 ms | 76.5 ms | 1.036× | 0.000 | slower | 1.0272× |
| `nqueens_choice/elixir` | 157.5 ms | 137.0 ms | 1.150× | 0.000 | slower | 1.0335× |
| `nqueens_choice/go` | 3.86 ms | 3.76 ms | 1.028× | 0.017 | slower | 1.0119× |

Geomean of now / baseline: 0.984×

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
| `compiler_allocs` | 2003497 | 2003220 | +0.01% |
| `core_size` | 378 | 378 | +0.00% |
| `vm_allocs` | 35080227 | 48866972 | -28.21% |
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

- Generated: 2026-12-05 17:15 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 6000 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `handler_sieve/flux` | 758.7 ms | 21.1 ms | 742.3 ms | 782.5 ms | 19.4 MiB | 22.65 G | 20.71× |
| `handler_sieve/flux-direct` | 954.7 ms | 11.9 ms | 946.4 ms | 968.3 ms | 18.8 MiB | 29.26 G | 26.06× |
| `handler_sieve/flux-native` | 36.6 ms | 0.70 ms | 34.9 ms | 39.2 ms | 2.4 MiB | 500.3 M | 1.00× |
| `handler_sieve/flux-native-direct` | 2.98 ms | 0.08 ms | 2.86 ms | 3.18 ms | 2.1 MiB | 57.5 M | 0.08× |
| `handler_sieve/rust` | 2.23 ms | 0.06 ms | 2.13 ms | 2.40 ms | 2.0 MiB | 31.7 M | 0.06× |
| `handler_sieve/python` | 52.0 ms | 2.24 ms | 49.1 ms | 58.9 ms | 10.3 MiB | 1.30 G | 1.42× |
| `handler_sieve/haskell` | 15.7 ms | 0.46 ms | 13.7 ms | 16.1 ms | 11.4 MiB | 167.6 M | 0.43× |
| `handler_sieve/ocaml` | 50.4 ms | 0.37 ms | 49.5 ms | 51.0 ms | 5.6 MiB | 364.0 M | 1.37× |
| `handler_sieve/erlang` | 79.4 ms | 1.84 ms | 77.2 ms | 88.3 ms | 60.9 MiB | 1.64 G | 2.17× |
| `handler_sieve/elixir` | 152.4 ms | 1.20 ms | 149.6 ms | 155.0 ms | 67.7 MiB | 2.57 G | 4.16× |
| `handler_sieve/go` | 2.73 ms | 0.12 ms | 2.50 ms | 2.99 ms | 4.5 MiB | 33.8 M | 0.07× |

VM / native: 20.71×

Effect overhead (with handlers / direct style): VM 0.79×, native 12.28×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/handler_sieve.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `handler_sieve/flux` | 758.7 ms | 881.5 ms | 0.861× | 0.081 | within noise | 0.8919× |
| `handler_sieve/flux-direct` | 954.7 ms | 1.169 s | 0.817× | 0.081 | within noise | 0.8208× |
| `handler_sieve/flux-native` | 36.6 ms | 60.8 ms | 0.602× | 0.000 | faster | 0.6906× |
| `handler_sieve/flux-native-direct` | 2.98 ms | 3.14 ms | 0.951× | 0.000 | faster | 1.0049× |
| `handler_sieve/rust` | 2.23 ms | 2.25 ms | 0.991× | 0.071 | within noise | 1.0095× |
| `handler_sieve/python` | 52.0 ms | 52.8 ms | 0.984× | 0.002 | faster | 1.0002× |
| `handler_sieve/haskell` | 15.7 ms | 16.6 ms | 0.947× | 0.000 | faster | 0.9993× |
| `handler_sieve/ocaml` | 50.4 ms | 53.8 ms | 0.936× | 0.000 | faster | 0.9985× |
| `handler_sieve/erlang` | 79.4 ms | 82.9 ms | 0.958× | 0.000 | faster | 0.9793× |
| `handler_sieve/elixir` | 152.4 ms | 173.1 ms | 0.880× | 0.000 | faster | 0.9781× |
| `handler_sieve/go` | 2.73 ms | 2.74 ms | 0.997× | 0.893 | within noise | 1.0065× |

Geomean of now / baseline: 0.894×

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
| `compiler_allocs` | 1988418 | 1988510 | -0.00% |
| `core_size` | 309 | 309 | +0.00% |
| `vm_allocs` | 20004010 | 20004799 | -0.00% |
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

- Generated: 2026-12-05 17:15 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 200000 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `mstate/flux` | 345.0 ms | 10.3 ms | 340.5 ms | 370.3 ms | 18.8 MiB | 8.32 G | 12.65× |
| `mstate/flux-direct` | 107.8 ms | 0.55 ms | 107.1 ms | 109.2 ms | 18.7 MiB | 2.03 G | 3.95× |
| `mstate/flux-native` | 27.3 ms | 0.41 ms | 26.5 ms | 28.7 ms | 86.2 MiB | 627.1 M | 1.00× |
| `mstate/flux-native-direct` | 1.33 ms | 0.06 ms | 1.24 ms | 1.54 ms | 2.1 MiB | 16.2 M | 0.05× |
| `mstate/rust` | 1.16 ms | 0.06 ms | 1.09 ms | 1.35 ms | 2.0 MiB | 13.9 M | 0.04× |
| `mstate/python` | 20.1 ms | 0.81 ms | 18.8 ms | 22.2 ms | 10.2 MiB | 338.1 M | 0.74× |
| `mstate/haskell` | 17.3 ms | 0.98 ms | 14.4 ms | 18.7 ms | 11.4 MiB | 48.4 M | 0.63× |
| `mstate/ocaml` | 11.2 ms | 0.72 ms | 10.5 ms | 15.2 ms | 4.8 MiB | 87.8 M | 0.41× |
| `mstate/erlang` | 76.2 ms | 0.69 ms | 75.1 ms | 77.9 ms | 60.9 MiB | 1.55 G | 2.80× |
| `mstate/elixir` | 150.0 ms | 2.07 ms | 147.3 ms | 157.5 ms | 67.9 MiB | 2.48 G | 5.50× |
| `mstate/go` | 1.64 ms | 0.09 ms | 1.52 ms | 2.04 ms | 4.4 MiB | 18.3 M | 0.06× |

VM / native: 12.65×

Effect overhead (with handlers / direct style): VM 3.20×, native 20.55×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/mstate.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `mstate/flux` | 345.0 ms | 404.5 ms | 0.853× | 0.001 | faster | 0.8590× |
| `mstate/flux-direct` | 107.8 ms | 111.3 ms | 0.968× | 0.000 | faster | 0.9579× |
| `mstate/flux-native` | 27.3 ms | 27.8 ms | 0.982× | 0.194 | within noise | 0.9834× |
| `mstate/flux-native-direct` | 1.33 ms | 1.56 ms | 0.849× | 0.000 | faster | 1.0187× |
| `mstate/rust` | 1.16 ms | 1.20 ms | 0.962× | 0.031 | faster | 1.0223× |
| `mstate/python` | 20.1 ms | 21.4 ms | 0.941× | 0.000 | faster | 0.9991× |
| `mstate/haskell` | 17.3 ms | 16.6 ms | 1.042× | 0.000 | slower | 1.0068× |
| `mstate/ocaml` | 11.2 ms | 11.2 ms | 1.005× | 0.467 | within noise | 1.0032× |
| `mstate/erlang` | 76.2 ms | 79.9 ms | 0.953× | 0.000 | faster | 0.9793× |
| `mstate/elixir` | 150.0 ms | 155.6 ms | 0.964× | 0.029 | faster | 0.9852× |
| `mstate/go` | 1.64 ms | 1.81 ms | 0.904× | 0.000 | faster | 1.0131× |

Geomean of now / baseline: 0.946×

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
| `compiler_allocs` | 1992653 | 1992777 | -0.01% |
| `core_size` | 271 | 271 | +0.00% |
| `vm_allocs` | 10003025 | 10003031 | -0.00% |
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

- Generated: 2026-12-05 17:16 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 6 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_ack/flux` | 125.4 ms | 1.13 ms | 123.4 ms | 128.4 ms | 19.0 MiB | 2.60 G | 30.90× |
| `rec_ack/flux-direct` | 107.0 ms | 1.07 ms | 105.2 ms | 110.6 ms | 18.9 MiB | 1.99 G | 26.37× |
| `rec_ack/flux-native` | 4.06 ms | 0.12 ms | 3.81 ms | 4.40 ms | 2.2 MiB | 82.1 M | 1.00× |
| `rec_ack/flux-native-direct` | 1.67 ms | 0.07 ms | 1.56 ms | 1.87 ms | 2.1 MiB | 17.1 M | 0.41× |
| `rec_ack/rust` | 1.54 ms | 0.05 ms | 1.44 ms | 1.68 ms | 2.0 MiB | 15.1 M | 0.38× |
| `rec_ack/python` | 22.4 ms | 0.48 ms | 21.5 ms | 24.0 ms | 10.6 MiB | 373.5 M | 5.52× |
| `rec_ack/haskell` | 17.0 ms | 0.96 ms | 13.5 ms | 18.3 ms | 11.3 MiB | 49.6 M | 4.18× |
| `rec_ack/ocaml` | 3.87 ms | 0.55 ms | 3.51 ms | 5.89 ms | 5.1 MiB | 57.0 M | 0.95× |
| `rec_ack/erlang` | 76.9 ms | 2.25 ms | 74.5 ms | 89.8 ms | 60.9 MiB | 1.54 G | 18.96× |
| `rec_ack/elixir` | 154.5 ms | 7.15 ms | 147.8 ms | 173.2 ms | 67.9 MiB | 2.49 G | 38.07× |
| `rec_ack/go` | 2.06 ms | 0.10 ms | 1.90 ms | 2.42 ms | 4.5 MiB | 20.8 M | 0.51× |

VM / native: 30.90×

Effect overhead (with handlers / direct style): VM 1.17×, native 2.44×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_ack.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_ack/flux` | 125.4 ms | 163.8 ms | 0.765× | 0.000 | faster | 0.7392× |
| `rec_ack/flux-direct` | 107.0 ms | 110.0 ms | 0.973× | 0.000 | faster | 0.9627× |
| `rec_ack/flux-native` | 4.06 ms | 137.7 ms | 0.029× | 0.000 | faster | 0.0308× |
| `rec_ack/flux-native-direct` | 1.67 ms | 1.67 ms | 1.000× | 0.667 | within noise | 1.0188× |
| `rec_ack/rust` | 1.54 ms | 1.52 ms | 1.014× | 0.044 | slower | 1.0188× |
| `rec_ack/python` | 22.4 ms | 22.1 ms | 1.013× | 0.001 | slower | 1.0002× |
| `rec_ack/haskell` | 17.0 ms | 17.9 ms | 0.950× | 0.006 | faster | 1.0060× |
| `rec_ack/ocaml` | 3.87 ms | 3.69 ms | 1.047× | 0.000 | slower | 1.0145× |
| `rec_ack/erlang` | 76.9 ms | 78.2 ms | 0.983× | 0.000 | faster | 0.9845× |
| `rec_ack/elixir` | 154.5 ms | 151.2 ms | 1.022× | 0.584 | within noise | 0.9922× |
| `rec_ack/go` | 2.06 ms | 2.05 ms | 1.006× | 0.677 | within noise | 1.0142× |

Geomean of now / baseline: 0.709×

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
| `compiler_allocs` | 1982570 | 1982570 | +0.00% |
| `core_size` | 274 | 274 | +0.00% |
| `vm_allocs` | 1463694 | 1549564 | -5.54% |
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

- Generated: 2026-12-05 17:16 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 28 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_fib/flux` | 397.6 ms | 5.60 ms | 390.6 ms | 406.5 ms | 18.8 MiB | 11.20 G | 14.65× |
| `rec_fib/flux-direct` | 162.5 ms | 2.90 ms | 159.0 ms | 172.5 ms | 18.7 MiB | 3.68 G | 5.99× |
| `rec_fib/flux-native` | 27.1 ms | 0.75 ms | 26.4 ms | 31.3 ms | 2.1 MiB | 769.3 M | 1.00× |
| `rec_fib/flux-native-direct` | 2.18 ms | 0.10 ms | 2.00 ms | 2.54 ms | 2.1 MiB | 30.2 M | 0.08× |
| `rec_fib/rust` | 1.61 ms | 0.05 ms | 1.51 ms | 1.72 ms | 2.0 MiB | 23.3 M | 0.06× |
| `rec_fib/python` | 51.2 ms | 0.65 ms | 49.3 ms | 53.4 ms | 10.2 MiB | 1.24 G | 1.89× |
| `rec_fib/haskell` | 16.4 ms | 0.65 ms | 13.8 ms | 17.3 ms | 11.4 MiB | 65.6 M | 0.60× |
| `rec_fib/ocaml` | 9.65 ms | 0.39 ms | 9.29 ms | 11.9 ms | 4.8 MiB | 220.8 M | 0.36× |
| `rec_fib/erlang` | 77.9 ms | 1.49 ms | 75.5 ms | 83.1 ms | 61.0 MiB | 1.57 G | 2.87× |
| `rec_fib/elixir` | 150.1 ms | 1.61 ms | 147.2 ms | 152.9 ms | 67.9 MiB | 2.51 G | 5.53× |
| `rec_fib/go` | 2.41 ms | 0.08 ms | 2.24 ms | 2.60 ms | 4.4 MiB | 33.9 M | 0.09× |

VM / native: 14.65×

Effect overhead (with handlers / direct style): VM 2.45×, native 12.48×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_fib.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_fib/flux` | 397.6 ms | 503.8 ms | 0.789× | 0.006 | faster | 0.7654× |
| `rec_fib/flux-direct` | 162.5 ms | 163.4 ms | 0.995× | 0.024 | faster | 0.9541× |
| `rec_fib/flux-native` | 27.1 ms | 176.5 ms | 0.154× | 0.000 | faster | 0.1805× |
| `rec_fib/flux-native-direct` | 2.18 ms | 2.20 ms | 0.989× | 0.139 | within noise | 1.0100× |
| `rec_fib/rust` | 1.61 ms | 1.95 ms | 0.824× | 0.000 | faster | 1.0130× |
| `rec_fib/python` | 51.2 ms | 51.0 ms | 1.005× | 0.006 | slower | 0.9999× |
| `rec_fib/haskell` | 16.4 ms | 17.9 ms | 0.915× | 0.000 | faster | 1.0042× |
| `rec_fib/ocaml` | 9.65 ms | 9.48 ms | 1.017× | 0.000 | slower | 1.0013× |
| `rec_fib/erlang` | 77.9 ms | 79.0 ms | 0.986× | 0.001 | faster | 0.9873× |
| `rec_fib/elixir` | 150.1 ms | 155.3 ms | 0.967× | 0.000 | faster | 0.9902× |
| `rec_fib/go` | 2.41 ms | 2.29 ms | 1.052× | 0.000 | slower | 1.0088× |

Geomean of now / baseline: 0.805×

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
| `compiler_allocs` | 1983530 | 1983455 | +0.00% |
| `core_size` | 271 | 271 | +0.00% |
| `vm_allocs` | 15429812 | 16458273 | -6.25% |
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

- Generated: 2026-12-05 17:16 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 25 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_tak/flux` | 562.6 ms | 5.33 ms | 556.3 ms | 570.4 ms | 18.8 MiB | 16.50 G | 13.08× |
| `rec_tak/flux-direct` | 257.7 ms | 2.51 ms | 252.9 ms | 262.6 ms | 18.8 MiB | 6.66 G | 5.99× |
| `rec_tak/flux-native` | 43.0 ms | 0.66 ms | 41.5 ms | 44.4 ms | 2.1 MiB | 1.16 G | 1.00× |
| `rec_tak/flux-native-direct` | 2.41 ms | 0.17 ms | 2.21 ms | 2.71 ms | 2.1 MiB | 46.5 M | 0.06× |
| `rec_tak/rust` | 2.17 ms | 0.07 ms | 2.05 ms | 2.43 ms | 2.0 MiB | 43.1 M | 0.05× |
| `rec_tak/python` | 83.0 ms | 1.68 ms | 80.6 ms | 88.6 ms | 10.2 MiB | 2.05 G | 1.93× |
| `rec_tak/haskell` | 16.0 ms | 0.77 ms | 13.6 ms | 16.8 ms | 11.4 MiB | 80.1 M | 0.37× |
| `rec_tak/ocaml` | 13.4 ms | 0.18 ms | 13.1 ms | 14.3 ms | 4.8 MiB | 306.1 M | 0.31× |
| `rec_tak/erlang` | 78.3 ms | 1.07 ms | 76.4 ms | 80.8 ms | 60.9 MiB | 1.59 G | 1.82× |
| `rec_tak/elixir` | 152.4 ms | 4.14 ms | 149.1 ms | 164.4 ms | 67.9 MiB | 2.53 G | 3.54× |
| `rec_tak/go` | 3.09 ms | 0.19 ms | 2.59 ms | 3.58 ms | 4.4 MiB | 50.1 M | 0.07× |

VM / native: 13.08×

Effect overhead (with handlers / direct style): VM 2.18×, native 17.83×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_tak.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_tak/flux` | 562.6 ms | 726.3 ms | 0.775× | 0.020 | faster | 0.7667× |
| `rec_tak/flux-direct` | 257.7 ms | 284.0 ms | 0.908× | 0.000 | faster | 0.8820× |
| `rec_tak/flux-native` | 43.0 ms | 248.3 ms | 0.173× | 0.000 | faster | 0.1964× |
| `rec_tak/flux-native-direct` | 2.41 ms | 2.46 ms | 0.982× | 0.216 | within noise | 1.0061× |
| `rec_tak/rust` | 2.17 ms | 2.13 ms | 1.019× | 0.004 | slower | 1.0066× |
| `rec_tak/python` | 83.0 ms | 82.1 ms | 1.012× | 0.002 | slower | 0.9999× |
| `rec_tak/haskell` | 16.0 ms | 17.3 ms | 0.926× | 0.000 | faster | 1.0067× |
| `rec_tak/ocaml` | 13.4 ms | 13.4 ms | 1.003× | 0.046 | slower | 1.0008× |
| `rec_tak/erlang` | 78.3 ms | 79.8 ms | 0.981× | 0.000 | faster | 0.9881× |
| `rec_tak/elixir` | 152.4 ms | 152.5 ms | 0.999× | 0.663 | within noise | 0.9864× |
| `rec_tak/go` | 3.09 ms | 3.06 ms | 1.009× | 0.515 | within noise | 1.0062× |

Geomean of now / baseline: 0.820×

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
| `compiler_allocs` | 1988062 | 1988039 | +0.00% |
| `core_size` | 304 | 304 | +0.00% |
| `vm_allocs` | 21971994 | 23374277 | -6.00% |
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

- Generated: 2026-12-05 17:17 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 16 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_motzkin/flux` | 489.0 ms | 4.16 ms | 483.9 ms | 494.0 ms | 18.9 MiB | 13.38 G | 17.30× |
| `rec_motzkin/flux-direct` | 280.4 ms | 2.79 ms | 276.4 ms | 285.1 ms | 18.8 MiB | 7.33 G | 9.92× |
| `rec_motzkin/flux-native` | 28.3 ms | 0.32 ms | 27.6 ms | 29.1 ms | 2.1 MiB | 778.2 M | 1.00× |
| `rec_motzkin/flux-native-direct` | 4.50 ms | 0.10 ms | 4.33 ms | 4.76 ms | 2.1 MiB | 106.7 M | 0.16× |
| `rec_motzkin/rust` | 1.81 ms | 0.10 ms | 1.65 ms | 2.07 ms | 2.0 MiB | 30.0 M | 0.06× |
| `rec_motzkin/python` | 84.7 ms | 2.35 ms | 82.6 ms | 93.8 ms | 10.2 MiB | 2.03 G | 3.00× |
| `rec_motzkin/haskell` | 15.9 ms | 0.82 ms | 13.7 ms | 18.4 ms | 11.4 MiB | 91.7 M | 0.56× |
| `rec_motzkin/ocaml` | 10.8 ms | 0.24 ms | 10.3 ms | 11.5 ms | 4.8 MiB | 234.0 M | 0.38× |
| `rec_motzkin/erlang` | 78.3 ms | 1.28 ms | 76.2 ms | 83.7 ms | 61.0 MiB | 1.60 G | 2.77× |
| `rec_motzkin/elixir` | 151.9 ms | 0.77 ms | 150.4 ms | 153.5 ms | 67.7 MiB | 2.54 G | 5.38× |
| `rec_motzkin/go` | 2.87 ms | 0.13 ms | 2.64 ms | 3.19 ms | 4.5 MiB | 49.0 M | 0.10× |

VM / native: 17.30×

Effect overhead (with handlers / direct style): VM 1.74×, native 6.29×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_motzkin.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_motzkin/flux` | 489.0 ms | 628.7 ms | 0.778× | 0.014 | faster | 0.7844× |
| `rec_motzkin/flux-direct` | 280.4 ms | 315.7 ms | 0.888× | 0.000 | faster | 0.8736× |
| `rec_motzkin/flux-native` | 28.3 ms | 146.5 ms | 0.193× | 0.000 | faster | 0.2201× |
| `rec_motzkin/flux-native-direct` | 4.50 ms | 4.70 ms | 0.957× | 0.001 | faster | 0.9988× |
| `rec_motzkin/rust` | 1.81 ms | 1.79 ms | 1.010× | 0.524 | within noise | 1.0099× |
| `rec_motzkin/python` | 84.7 ms | 85.1 ms | 0.995× | 0.001 | faster | 0.9968× |
| `rec_motzkin/haskell` | 15.9 ms | 17.3 ms | 0.922× | 0.000 | faster | 1.0032× |
| `rec_motzkin/ocaml` | 10.8 ms | 11.0 ms | 0.977× | 0.004 | faster | 1.0011× |
| `rec_motzkin/erlang` | 78.3 ms | 79.0 ms | 0.991× | 0.003 | faster | 0.9865× |
| `rec_motzkin/elixir` | 151.9 ms | 152.5 ms | 0.996× | 0.231 | within noise | 0.9912× |
| `rec_motzkin/go` | 2.87 ms | 2.86 ms | 1.004× | 0.733 | within noise | 1.0069× |

Geomean of now / baseline: 0.821×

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
| `compiler_allocs` | 1998766 | 1998739 | +0.00% |
| `core_size` | 371 | 371 | +0.00% |
| `vm_allocs` | 17596790 | 18652701 | -5.66% |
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

- Generated: 2026-12-05 17:17 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 30000 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_sudan/flux` | 566.4 ms | 6.64 ms | 562.1 ms | 577.3 ms | 18.8 MiB | 16.78 G | 18.18× |
| `rec_sudan/flux-direct` | 326.8 ms | 3.21 ms | 323.0 ms | 332.8 ms | 18.8 MiB | 9.17 G | 10.49× |
| `rec_sudan/flux-native` | 31.2 ms | 0.35 ms | 30.5 ms | 32.3 ms | 2.1 MiB | 860.2 M | 1.00× |
| `rec_sudan/flux-native-direct` | 2.30 ms | 0.07 ms | 2.21 ms | 2.52 ms | 2.1 MiB | 42.4 M | 0.07× |
| `rec_sudan/rust` | 1.96 ms | 0.13 ms | 1.71 ms | 2.28 ms | 2.0 MiB | 33.8 M | 0.06× |
| `rec_sudan/python` | 119.3 ms | 1.59 ms | 116.3 ms | 122.7 ms | 10.2 MiB | 3.12 G | 3.83× |
| `rec_sudan/haskell` | 16.0 ms | 0.60 ms | 14.0 ms | 16.8 ms | 11.4 MiB | 77.2 M | 0.51× |
| `rec_sudan/ocaml` | 16.7 ms | 0.13 ms | 16.4 ms | 17.0 ms | 4.8 MiB | 238.6 M | 0.54× |
| `rec_sudan/erlang` | 78.5 ms | 1.07 ms | 76.0 ms | 80.3 ms | 60.9 MiB | 1.61 G | 2.52× |
| `rec_sudan/elixir` | 151.7 ms | 1.03 ms | 150.3 ms | 154.9 ms | 67.9 MiB | 2.56 G | 4.87× |
| `rec_sudan/go` | 3.16 ms | 0.14 ms | 2.77 ms | 3.43 ms | 4.4 MiB | 52.7 M | 0.10× |

VM / native: 18.18×

Effect overhead (with handlers / direct style): VM 1.73×, native 13.57×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_sudan.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_sudan/flux` | 566.4 ms | 713.5 ms | 0.794× | 0.020 | faster | 0.8097× |
| `rec_sudan/flux-direct` | 326.8 ms | 356.2 ms | 0.917× | 0.001 | faster | 0.9089× |
| `rec_sudan/flux-native` | 31.2 ms | 168.0 ms | 0.185× | 0.000 | faster | 0.2383× |
| `rec_sudan/flux-native-direct` | 2.30 ms | 2.35 ms | 0.978× | 0.003 | faster | 1.0065× |
| `rec_sudan/rust` | 1.96 ms | 1.77 ms | 1.110× | 0.000 | slower | 1.0084× |
| `rec_sudan/python` | 119.3 ms | 119.0 ms | 1.002× | 0.285 | within noise | 0.9998× |
| `rec_sudan/haskell` | 16.0 ms | 17.3 ms | 0.924× | 0.000 | faster | 1.0037× |
| `rec_sudan/ocaml` | 16.7 ms | 16.9 ms | 0.984× | 0.000 | faster | 1.0010× |
| `rec_sudan/erlang` | 78.5 ms | 83.2 ms | 0.943× | 0.000 | faster | 0.9802× |
| `rec_sudan/elixir` | 151.7 ms | 155.6 ms | 0.975× | 0.001 | faster | 0.9913× |
| `rec_sudan/go` | 3.16 ms | 3.10 ms | 1.020× | 0.031 | slower | 1.0055× |

Geomean of now / baseline: 0.828×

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
| `compiler_allocs` | 1987265 | 1987240 | +0.00% |
| `core_size` | 313 | 313 | +0.00% |
| `vm_allocs` | 17462978 | 18482983 | -5.52% |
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

- Generated: 2026-12-05 17:17 UTC
- Machine: macos-aarch64
- Runs: 3 to 50, as hyperfine chose, warmup: 1
- Workload: 10000 (smoke)
- Toolchains: flux 9f697f6d; hyperfine 2.0.0; rustc 1.100.1 (20ddd0171 2026-11-25); Python 3.9.6; ghc 9.10.3; ocamlopt 5.5.2; erlang OTP 29; elixir 1.20.5; go1.27.4 darwin/arm64

| Case | Mean | ± σ | Min | Max | Peak RSS | Instructions | × native |
|:---|---:|---:|---:|---:|---:|---:|---:|
| `rec_evenodd/flux` | 92.2 ms | 0.88 ms | 90.7 ms | 94.1 ms | 20.9 MiB | 1.50 G | 57.27× |
| `rec_evenodd/flux-direct` | 90.0 ms | 1.14 ms | 88.5 ms | 94.0 ms | 18.7 MiB | 1.44 G | 55.91× |
| `rec_evenodd/flux-native` | 1.61 ms | 0.09 ms | 1.50 ms | 1.85 ms | 2.9 MiB | 23.0 M | 1.00× |
| `rec_evenodd/flux-native-direct` | 1.24 ms | 0.05 ms | 1.16 ms | 1.41 ms | 2.1 MiB | 15.3 M | 0.77× |
| `rec_evenodd/rust` | 1.15 ms | 0.06 ms | 1.08 ms | 1.42 ms | 2.0 MiB | 13.9 M | 0.71× |
| `rec_evenodd/python` | 14.1 ms | 0.40 ms | 13.1 ms | 15.1 ms | 10.2 MiB | 175.1 M | 8.77× |
| `rec_evenodd/haskell` | 16.9 ms | 1.08 ms | 13.8 ms | 18.3 ms | 11.4 MiB | 47.8 M | 10.48× |
| `rec_evenodd/ocaml` | 2.12 ms | 0.42 ms | 1.76 ms | 3.27 ms | 6.2 MiB | 26.5 M | 1.32× |
| `rec_evenodd/erlang` | 79.3 ms | 0.82 ms | 78.2 ms | 81.7 ms | 61.4 MiB | 1.61 G | 49.29× |
| `rec_evenodd/elixir` | 150.8 ms | 4.26 ms | 147.3 ms | 164.4 ms | 67.9 MiB | 2.48 G | 93.71× |
| `rec_evenodd/go` | 1.58 ms | 0.09 ms | 1.45 ms | 1.81 ms | 4.4 MiB | 17.7 M | 0.98× |

VM / native: 57.27×

Effect overhead (with handlers / direct style): VM 1.02×, native 1.30×

### Against the baseline

Baseline: `benchmarks/baselines/macos-aarch64/rec_evenodd.json`

| Case | Mean now | Baseline | Now / baseline | p | Verdict | Instructions now / baseline |
|:---|---:|---:|---:|---:|:---|---:|
| `rec_evenodd/flux` | 92.2 ms | 180.3 ms | 0.511× | 0.000 | faster | 0.5832× |
| `rec_evenodd/flux-direct` | 90.0 ms | 90.4 ms | 0.995× | 0.012 | faster | 0.9972× |
| `rec_evenodd/flux-native` | 1.61 ms | 349.9 ms | 0.005× | 0.000 | faster | 0.0062× |
| `rec_evenodd/flux-native-direct` | 1.24 ms | 1.33 ms | 0.928× | 0.000 | faster | 1.0203× |
| `rec_evenodd/rust` | 1.15 ms | 1.28 ms | 0.900× | 0.000 | faster | 1.0207× |
| `rec_evenodd/python` | 14.1 ms | 16.3 ms | 0.864× | 0.000 | faster | 0.9982× |
| `rec_evenodd/haskell` | 16.9 ms | 17.1 ms | 0.986× | 0.565 | within noise | 1.0068× |
| `rec_evenodd/ocaml` | 2.12 ms | 2.37 ms | 0.894× | 0.000 | faster | 1.0147× |
| `rec_evenodd/erlang` | 79.3 ms | 83.6 ms | 0.949× | 0.000 | faster | 0.9797× |
| `rec_evenodd/elixir` | 150.8 ms | 157.1 ms | 0.960× | 0.001 | faster | 0.9862× |
| `rec_evenodd/go` | 1.58 ms | 1.55 ms | 1.017× | 0.097 | within noise | 1.0119× |

Geomean of now / baseline: 0.549×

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
| `compiler_allocs` | 1985131 | 1985287 | -0.01% |
| `core_size` | 263 | 263 | +0.00% |
| `vm_allocs` | 153003 | 163008 | -6.14% |
| `vm_instructions` | 241901 | 241901 | +0.00% |
<!-- rec-evenodd-report:end -->
