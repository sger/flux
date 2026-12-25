//! Snapshots of the programs under `tests/programs/`, one function per folder.

use super::examples_fixtures_snapshots::snapshot_subdir;

fn run_subdir(subdir: &str) {
    snapshot_subdir("tests/programs", subdir, "../snapshots/programs");
}

#[test]
fn programs_aether() {
    run_subdir("aether");
}

#[test]
fn programs_benchmarks() {
    run_subdir("benchmarks");
}

#[test]
fn programs_diagnostics() {
    run_subdir("diagnostics");
}

#[test]
fn programs_flow() {
    run_subdir("flow");
}

#[test]
fn programs_functions() {
    run_subdir("functions");
}

#[test]
fn programs_generics() {
    run_subdir("generics");
}

#[test]
fn programs_imports() {
    run_subdir("imports");
}

#[test]
fn programs_module_graph() {
    run_subdir("ModuleGraph");
}

#[test]
fn programs_modules() {
    run_subdir("Modules");
}

#[test]
fn programs_namespaces() {
    run_subdir("namespaces");
}

#[test]
fn programs_patterns() {
    run_subdir("patterns");
}

#[test]
fn programs_performance() {
    run_subdir("performance");
}

#[test]
fn programs_primop() {
    run_subdir("primop");
}

#[test]
fn programs_roots() {
    run_subdir("roots");
}

#[test]
fn programs_runtime_boundaries() {
    run_subdir("runtime_boundaries");
}

#[test]
fn programs_sealing() {
    run_subdir("sealing");
}

#[test]
fn programs_strict_types() {
    run_subdir("strict_types");
}

#[test]
fn programs_tail_call() {
    run_subdir("tail_call");
}

#[test]
fn programs_type_classes() {
    run_subdir("type_classes");
}

#[test]
fn programs_type_inference() {
    run_subdir("type_inference");
}

#[test]
fn programs_type_system() {
    run_subdir("type_system");
}
