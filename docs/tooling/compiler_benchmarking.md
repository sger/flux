# Compiler Benchmarking

This guide documents compile-path micro-benchmarking for `Compiler::compile_with_opts`.

## Quick Start

From repository root:

```bash
cargo bench --bench compiler_compile_bench
rm -rf baseline_compiler_criterion
cp -r target/criterion baseline_compiler_criterion

# run again after compiler changes
cargo bench --bench compiler_compile_bench
```

## Benchmark Target

- Benchmark file: `benches/compiler_compile_bench.rs`
- Cargo target:
  - `[[bench]]`
  - `name = "compiler_compile_bench"`
  - `harness = false`

## Measured Paths

`compiler_compile_bench` measures two compile modes for representative pre-parsed programs:

1. `compile_with_opts(program, false, false)`
2. `compile_with_opts(program, false, true)`

This isolates non-optimized compile/analyze-path overhead, including clone behavior.

## Logging and Artifacts

```bash
mkdir -p perf_logs
ts=$(date +%Y%m%d-%H%M%S)

cargo bench --bench compiler_compile_bench 2>&1 | tee perf_logs/compiler-bench-${ts}.log
cp -r target/criterion perf_logs/compiler-criterion-${ts}
```

## Finding the slow pass

The benchmark says that compiling got slower. `--pass-times` says where the time went:

```bash
cargo run --release -- file.flx --no-cache --pass-times
cargo run --release --features llvm -- file.flx --native --no-cache --pass-times
```

The report goes to stderr before the program starts, or before the compiler stops on an error. The
slowest row comes first, `x540` means that a pass ran 540 times, and `other` is time that no row
above it claims. Rows under 0.05 ms are left out.

It has two parts, and their times can't be added to each other:

- **`total`** is the time you waited, split into the steps of the run.
- **`compile: 18 modules, added up`** is the work of all the modules. They compile in parallel, so this
  can be several times the wait. A native build has a `check` part too, because it checks every module
  before it compiles each one. Its `vm compile` row is there because the VM's compiler reports some of
  the errors.

Things to know when you read it:

- Without `--no-cache`, a cached module skips its passes, and the report shows what loading it cost.
- The times are elapsed times, so they include waiting for the disk and for `clang`, and they grow on
  a busy machine. For steadier numbers, compile one module at a time with `RAYON_NUM_THREADS=1`.
- `clang` is one row. `clang -ftime-report` breaks it down.
- Timing the passes makes the compiler run about 1% more instructions. Without the flag, the cost is too
  small to measure.
- The flag isn't for `--test` or the dump flags.

To compare two compilers, write the times to a file from each and compare the files. The table names
the passes that changed most:

```bash
flux file.flx --no-cache --pass-times --stats-json base.json
flux file.flx --no-cache --pass-times --stats-json head.json   # the other compiler
cargo xtask bench stats-diff base.json head.json
```

## Validation Notes

Compiler optimizations must preserve diagnostics behavior.
Run parity and release checks after benchmarked changes:

```bash
cargo test-all
cargo run --features llvm -- parity-check tests/parity --ways vm,llvm
```
