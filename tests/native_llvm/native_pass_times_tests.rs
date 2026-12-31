//! `--pass-times` on a native build, which checks every module and then
//! compiles each one to an object.

#![cfg(feature = "llvm")]

use crate::support::flux_runner::flux_source;

#[test]
fn a_native_build_times_its_own_passes_and_tools() {
    let ran = flux_source("fn main() with IO {\n    print(6 * 7)\n}\n", "native-pass-times")
        .native()
        .no_cache()
        .args(&["--pass-times"])
        .run();
    assert!(ran.success, "{}", ran.stderr);
    assert_eq!(ran.stdout.trim(), "42");
    for row in ["check modules", "compile modules", "aether to lir", "lir to llvm", "link"] {
        let shown = ran.stderr.lines().any(|line| line.trim_start().starts_with(row));
        assert!(shown, "no `{row}` in:\n{}", ran.stderr);
    }
    // One of these made the object files.
    let tool = |line: &str| ["clang ", "llc "].iter().any(|t| line.trim_start().starts_with(t));
    assert!(ran.stderr.lines().any(tool), "{}", ran.stderr);
}
