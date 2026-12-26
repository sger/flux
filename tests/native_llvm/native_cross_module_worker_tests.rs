//! Which functions get a raw Int worker when they call another module
//! (KI-256, KI-039).
//!
//! `--dump-lir` merges the program's modules, so it has no imported call to
//! show. This builds the program as `flux --native` does, each module by
//! itself, and reads the workers' names from the executable's symbols.

#![cfg(feature = "llvm")]

use std::process::Command;

use crate::support::scratch;
use scratch::Scratch;
use scratch::workspace_root;

const STEPS: &str = r#"module Steps {
    public fn next(n: Int) -> Int { n + 1 }

    public fn shown(n: Int) -> Int with IO {
        print(n)
        n + 1
    }

    public fn applied(f: (Int) -> Int, n: Int) -> Int { f(n) }
}
"#;

const ENTRY: &str = r#"import Steps as Steps exposing (next)

fn qualified(n: Int, top: Int) -> Int {
    if n < top { qualified(Steps.next(n), top) } else { n }
}

fn exposed(n: Int, top: Int) -> Int {
    if n < top { exposed(next(n), top) } else { n }
}

fn paired(n: Int, turns: Int) -> (Int, Int) {
    if n < 9 { paired(Steps.next(n), turns + 1) } else { (n, turns) }
}

fn effectful(n: Int, top: Int) -> Int with IO {
    if n < top { effectful(Steps.shown(n), top) } else { n }
}

fn higher_order(n: Int, top: Int, f: (Int) -> Int) -> Int {
    if n < top { higher_order(Steps.applied(f, n), top, f) } else { n }
}

fn main() with IO {
    print(qualified(1, 5))
    print(exposed(4611686018427387900, 4611686018427387906))
    let (n, turns) = paired(6, 0)
    print(n * 10 + turns)
    print(effectful(1, 3))
    print(higher_order(1, 7, \x -> x + 2))
}
"#;

#[test]
fn a_loop_that_calls_a_pure_import_has_a_worker() {
    let scratch = Scratch::new("native-cross-module-worker");
    scratch.write("Steps.flx", STEPS);
    let entry = scratch.write("main.flx", ENTRY);
    let binary = scratch.join("program");

    let mut args = vec![
        entry.to_string_lossy().into_owned(),
        "--root".to_string(),
        scratch.path().to_string_lossy().into_owned(),
        "--no-cache".to_string(),
        "--native".to_string(),
        "--emit-binary".to_string(),
        "-o".to_string(),
        binary.to_string_lossy().into_owned(),
    ];
    args.extend(scratch.cache_args());
    let built = Command::new(env!("CARGO_BIN_EXE_flux"))
        .current_dir(workspace_root())
        .args(args)
        .output()
        .expect("build the program");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));

    let binary = if cfg!(windows) { binary.with_extension("exe") } else { binary };
    let ran = Command::new(&binary).output().expect("run the program");
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"),
        "5\n4611686018427387906\n93\n1\n2\n3\n7\n"
    );

    // An executable for Windows keeps no local symbols.
    if cfg!(windows) {
        return;
    }
    let bytes = std::fs::read(&binary).expect("read the program");
    let has_worker = |name: &str| {
        let symbol = format!("flux_main_{name}$w");
        bytes.windows(symbol.len()).any(|window| window == symbol.as_bytes())
    };
    for name in ["qualified", "exposed", "paired"] {
        assert!(has_worker(name), "`{name}` has no worker");
    }
    for name in ["effectful", "higher_order"] {
        assert!(!has_worker(name), "`{name}` has a worker");
    }
}
