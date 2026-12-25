#!/usr/bin/env bash
set -euo pipefail

# Local release preflight for Flux.
# Mirrors release/CI quality gates before tagging.

run_cmd() {
  echo
  echo "==> $*"
  "$@"
}

run_cmd cargo fmt --all -- --check
run_cmd cargo clippy --all-targets --all-features -- -D warnings
run_cmd cargo test --all --all-features
run_cmd cargo run -- --test examples/tests/array_test.flx
run_cmd cargo run -- parity-check tests/parity --ways vm,llvm,vm_cached,vm_strict,llvm_strict
run_cmd cargo run -- parity-check examples/guide --ways vm,llvm,vm_cached,vm_strict,llvm_strict
run_cmd cargo run -- parity-check tests/parity_debug --ways vm_debug,llvm_debug

# Expanded parity sweep (--compile) across release-green example folders.
# Excluded by design: parser_errors, compiler_errors, runtime_errors,
# diagnostics (all fail-on-purpose). Also excluded until release-green under
# forced vm/llvm ways: effects, type_classes, type_system.
PARITY_FOLDERS=(
  examples/{aether,benchmarks,flow,functions,guide_type_system}
  examples/{imports,io,ModuleGraph,Modules,namespaces}
  examples/{optimizations,patterns,performance,roots,runtime_boundaries}
  examples/{sealing,tail_call,tests,type_inference}
  tests/programs/primop
  tests/programs/strict_types
  # Only the working subtree of the generics capability map. `tests/programs/generics`
  # as a whole cannot go here: `failing/` is fail-on-purpose by construction,
  # the same reason parser_errors and runtime_errors are excluded above.
  # Swept clean 30/30 on vm,llvm on 2026-09-11.
  tests/programs/generics/working/accepts
)
for folder in "${PARITY_FOLDERS[@]}"; do
  run_cmd cargo run -- parity-check "$folder" --compile --ways vm,llvm
done

echo
echo "Release preflight passed."
