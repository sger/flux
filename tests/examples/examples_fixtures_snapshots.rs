use crate::support::diagnostics_env;
use crate::support::examples_snapshot;

use std::path::Path;

// Each function covers one top-level examples/ subdirectory so that
// `cargo test -j` can run them in parallel instead of compiling every
// fixture sequentially inside a single test function.

fn is_excluded(name: &str) -> bool {
    name.contains("max_errors")
}

/// Snapshots every program under `corpus/subdir` into `snapshots`.
pub fn snapshot_subdir(corpus: &str, subdir: &str, snapshots: &str) {
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (_lock, _guard) = diagnostics_env::with_no_color(Some("1"));
    let cases = examples_snapshot::run_fixture_subdir_snapshots(workspace_root, corpus, subdir)
        .unwrap_or_else(|e| panic!("{e}"));
    for case in cases.into_iter().filter(|c| !is_excluded(&c.snapshot_name)) {
        insta::with_settings!({
            snapshot_path => snapshots,
            prepend_module_to_snapshot => false,
            omit_expression => true,
        }, {
            insta::assert_snapshot!(case.snapshot_name, case.transcript);
        });
    }
}

fn run_subdir(subdir: &str) {
    snapshot_subdir("examples", subdir, "../snapshots/examples_fixtures");
}

#[test]
fn examples_module_graph() {
    run_subdir("ModuleGraph");
}

#[test]
fn examples_modules() {
    run_subdir("Modules");
}

#[test]
fn examples_aether() {
    run_subdir("aether");
}

#[test]
fn examples_async() {
    run_subdir("async");
}

#[test]
fn examples_benchmarks() {
    run_subdir("benchmarks");
}

#[test]
fn examples_diagnostics() {
    run_subdir("diagnostics");
}

#[test]
fn examples_effects() {
    run_subdir("effects");
}

#[test]
fn examples_flow() {
    run_subdir("flow");
}

#[test]
fn examples_functions() {
    run_subdir("functions");
}

#[test]
fn examples_generics() {
    run_subdir("generics");
}

#[test]
fn examples_guide() {
    run_subdir("guide");
}

#[test]
fn examples_guide_async() {
    run_subdir("guide_async");
}

#[test]
fn examples_guide_type_system() {
    run_subdir("guide_type_system");
}

#[test]
fn examples_http() {
    run_subdir("http");
}

#[test]
fn examples_imports() {
    run_subdir("imports");
}

#[test]
fn examples_io() {
    run_subdir("io");
}

#[test]
fn examples_namespaces() {
    run_subdir("namespaces");
}

#[test]
fn examples_optimizations() {
    run_subdir("optimizations");
}

#[test]
fn examples_patterns() {
    run_subdir("patterns");
}

#[test]
fn examples_performance() {
    run_subdir("performance");
}

#[test]
fn examples_primop() {
    run_subdir("primop");
}

#[test]
fn examples_roots() {
    run_subdir("roots");
}

#[test]
fn examples_runtime_boundaries() {
    run_subdir("runtime_boundaries");
}

#[test]
fn examples_sealing() {
    run_subdir("sealing");
}

#[test]
fn examples_strict_types() {
    run_subdir("strict_types");
}

#[test]
fn examples_tail_call() {
    run_subdir("tail_call");
}

#[test]
fn examples_tests() {
    run_subdir("tests");
}

#[test]
fn examples_type_classes() {
    run_subdir("type_classes");
}

#[test]
fn examples_type_inference() {
    run_subdir("type_inference");
}
