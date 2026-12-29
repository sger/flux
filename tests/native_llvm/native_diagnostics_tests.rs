//! The diagnostics of a native build, which compiles each module by itself
//! after a first pass has checked them all.

#![cfg(feature = "llvm")]

use std::process::Command;

use crate::support::scratch;
use scratch::Scratch;
use scratch::workspace_root;

/// Builds `main.flx` from `files` natively, without a cache. Returns whether
/// that succeeded, and what it printed.
fn build(label: &str, files: &[(&str, &str)]) -> (bool, String) {
    let scratch = Scratch::new(label);
    for (name, source) in files {
        scratch.write(name, source);
    }
    let built = Command::new(env!("CARGO_BIN_EXE_flux"))
        .current_dir(workspace_root())
        .arg(scratch.join("main.flx"))
        .arg("--root")
        .arg(scratch.path())
        .args(["--no-cache", "--native", "--emit-binary", "-o"])
        .arg(scratch.join("program"))
        .args(scratch.cache_args())
        .output()
        .expect("build the program");
    let printed = [built.stdout, built.stderr].concat();
    (built.status.success(), String::from_utf8_lossy(&printed).into_owned())
}

#[test]
fn a_warning_is_shown_once() {
    let shapes = "module Shapes {\n    data Shape { Dot(Int), Empty }\n    \
        public fn dot() -> Shape { Dot(1) }\n}\n";
    let main = "import Shapes\n\nfn main() {\n    let _dot = Shapes.Dot(1)\n}\n";
    let (succeeded, printed) =
        build("native-warning-once", &[("Shapes.flx", shapes), ("main.flx", main)]);

    assert!(succeeded, "{printed}");
    assert_eq!(printed.matches("[W201]").count(), 1, "{printed}");
}

/// The first pass accepts this program: one compiler checks every module
/// there, and it still knows `size` from `Cls` (KI-371).
#[test]
fn an_error_that_only_the_native_compile_finds_is_reported() {
    let cls = "module Cls {\n    public class Size<a> { fn size(x: a) -> Int }\n    \
        public instance Size<Int> { fn size(x) { x + 1 } }\n}\n";
    let mid = "import Cls as Cls\nmodule Mid { public fn two() -> Int { Cls.size(1) } }\n";
    let main = "import Mid as Mid\nfn main() with IO { print(size(1)) }\n";
    let (succeeded, printed) =
        build("native-only-error", &[("Cls.flx", cls), ("Mid.flx", mid), ("main.flx", main)]);

    assert!(!succeeded, "{printed}");
    assert!(printed.contains("[E004]"), "{printed}");
}
