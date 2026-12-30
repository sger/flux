//! Which calls a native program makes to read an array (KI-283).
//!
//! Each module is compiled to an object of its own, which names every
//! function it calls outside itself.

#![cfg(feature = "llvm")]

use std::process::Command;

use crate::support::scratch;
use scratch::{Scratch, workspace_root};

/// A module with functions of the same names, which are ordinary calls.
const MINE: &str = r#"import Flow.Array as Array

module Mine {
    public fn get_or(xs: Array<Int>, i: Int, default: Int) -> Int {
        100 + Array.get_or(xs, i, default)
    }

    public fn length(xs: Array<Int>) -> Int { 100 + Array.length(xs) }
}
"#;

/// Builds `main` beside `Mine.flx`, checks what it prints, and gives the
/// object `main` was compiled to.
fn object_of(main: &str, optimize: bool, expected: &str) -> Vec<u8> {
    let scratch = Scratch::new("native-array-read");
    scratch.write("Mine.flx", MINE);
    let entry = scratch.write("reads.flx", main);
    let binary = scratch.join("program");
    let mut args = vec![
        entry.to_string_lossy().into_owned(),
        "--root".to_string(),
        scratch.path().to_string_lossy().into_owned(),
        "--native".to_string(),
        "--emit-binary".to_string(),
        "-o".to_string(),
        binary.to_string_lossy().into_owned(),
    ];
    if optimize {
        args.push("-O".to_string());
    }
    let cache_args = scratch.cache_args();
    args.extend(cache_args.iter().map(|arg| arg.to_string()));
    let built = Command::new(env!("CARGO_BIN_EXE_flux"))
        .current_dir(workspace_root())
        .args(args)
        .output()
        .expect("build the program");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));

    let binary = if cfg!(windows) { binary.with_extension("exe") } else { binary };
    let ran = Command::new(&binary).output().expect("run the program");
    assert_eq!(String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"), expected);

    let mut folders = vec![scratch.path().to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("read a cache folder").flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                folders.push(path);
            } else if name.starts_with("reads-") && (name.ends_with(".o") || name.ends_with(".obj"))
            {
                return std::fs::read(path).expect("read the object");
            }
        }
    }
    panic!("no object for reads.flx in the cache");
}

fn names(object: &[u8], symbol: &str) -> bool {
    object.windows(symbol.len()).any(|window| window == symbol.as_bytes())
}

/// The read is emitted where the program asks for it, however it names the
/// function, and only the runtime's is left for the cases it can't answer.
#[test]
fn an_array_read_does_not_call_the_library_ki283() {
    let source = r#"import Flow.Array as Array
import Flow.Array as Other
import Flow.Array exposing (get_or)

fn total(xs: Array<Int>, i: Int, acc: Int) -> Int {
    if i == Array.length(xs) { acc } else { total(xs, i + 1, acc + Array.get_or(xs, i, 0)) }
}

fn main() with IO {
    let xs = [|1, 2, 3|]
    print(total(xs, 0, 0))
    print((Other.get_or(xs, 1, 9), get_or(xs, 3, 9), Other.length(xs)))
}
"#;
    for optimize in [false, true] {
        let object = object_of(source, optimize, "6\n(2, 9, 3)\n");
        for wrapper in ["flux_Flow_Array_get_or", "flux_Flow_Array_length"] {
            assert!(!names(&object, wrapper), "calls `{wrapper}` (optimize: {optimize})");
        }
        assert!(names(&object, "flux_array_get_or"), "the runtime's read is not there to fall to");
    }
}

/// Only the library's functions are primitives. A module imported under the
/// name `Array` keeps its own.
#[test]
fn a_module_imported_as_array_keeps_its_own_functions_ki283() {
    let source = r#"import Mine as Array

fn main() with IO {
    let xs = [|1, 2, 3|]
    print((Array.get_or(xs, 1, 9), Array.get_or(xs, 7, 9), Array.length(xs)))
}
"#;
    let object = object_of(source, true, "(102, 109, 103)\n");
    assert!(names(&object, "flux_Mine_get_or"));
    assert!(names(&object, "flux_Mine_length"));
}
