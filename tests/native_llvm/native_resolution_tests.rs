//! Native/VM parity regressions for qualified imported-member resolution.

#![cfg(feature = "llvm")]

use std::process::Command;
use std::sync::{Mutex, OnceLock};

use crate::support::scratch;
use scratch::Scratch;
use scratch::workspace_root;

static NATIVE_RESOLUTION_TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn run_source(source: &str, native: bool) -> (String, String, bool) {
    run_named("fixture.flx", source, native)
}

/// Runs `source` from a file called `file_name`, whose stem becomes part of
/// the native symbols of its functions.
fn run_named(file_name: &str, source: &str, native: bool) -> (String, String, bool) {
    let _guard = NATIVE_RESOLUTION_TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .expect("native resolution test lock poisoned");

    let scratch = Scratch::new(if native {
        "native-qualified-resolution"
    } else {
        "vm-qualified-resolution"
    });
    let path = scratch.write(file_name, source);
    let mut args = vec![path.to_string_lossy().into_owned(), "--no-cache".to_string()];
    args.extend(scratch.cache_args());
    if native {
        args.push("--native".to_string());
    }

    let output = Command::new(env!("CARGO_BIN_EXE_flux"))
        .current_dir(workspace_root())
        .args(args)
        .output()
        .expect("run qualified-resolution fixture");

    (
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        output.status.success(),
    )
}

#[test]
fn qualified_imported_member_beats_same_named_local_on_both_backends() {
    let source = r#"
import Flow.Json as Json

fn as_string(found: Json, key: String) -> String {
    match Json.as_string(found, key) {
        JsonErr(_) -> "err",
        JsonOk(text) -> text,
    }
}

fn main() with IO {
    println(as_string(Json.string("hi"), "k"))
}
"#;

    let (vm_stdout, vm_stderr, vm_ok) = run_source(source, false);
    let (native_stdout, native_stderr, native_ok) = run_source(source, true);

    assert!(
        vm_ok,
        "qualified-resolution fixture failed on the VM:\nstdout:\n{vm_stdout}\nstderr:\n{vm_stderr}"
    );
    assert!(
        native_ok,
        "qualified-resolution fixture failed natively:\nstdout:\n{native_stdout}\nstderr:\n{native_stderr}"
    );
    assert!(vm_stdout.contains("hi"), "VM output was:\n{vm_stdout}");
    assert!(native_stdout.contains("hi"), "native output was:\n{native_stdout}");
}

/// `concat` in `string.flx` has the symbol of the runtime's own string join.
/// The linker kept the program's, so every join in the program called it.
#[test]
fn a_function_never_replaces_the_runtimes_of_the_same_symbol_ki383() {
    let source = r#"
fn concat(a: String, b: String) -> String {
    if a == "" { b } else { "mine" }
}

fn main() with IO {
    let two = to_string(1 + 1)
    println("joined " + two)
    println("n = #{two}!")
    println(concat("a", "b"))
}
"#;
    let (vm, _, vm_ok) = run_named("string.flx", source, false);
    let (native, stderr, native_ok) = run_named("string.flx", source, true);
    assert!(vm_ok && native_ok, "native stdout:\n{native}\nstderr:\n{stderr}");
    assert!(vm.contains("joined 2"), "VM output was:\n{vm}");
    assert_eq!(native, vm);
}

/// The runtime is one object, so every program links all of it, and a second
/// definition of any of its functions is an error on ELF.
#[test]
fn a_function_with_the_symbol_of_an_unused_runtime_function_links_ki383() {
    for (file_name, function) in
        [("json.flx", "parse"), ("chan.flx", "send"), ("task.flx", "spawn"), ("tcp.flx", "read")]
    {
        let source = format!(
            "fn {function}(n: Int) -> Int {{ if n > 9 {{ n }} else {{ {function}(n + 1) }} }}\n\
             fn main() with IO {{ print({function}(1)) }}\n"
        );
        let (stdout, stderr, ok) = run_named(file_name, &source, true);
        assert!(ok, "{file_name} failed natively:\nstdout:\n{stdout}\nstderr:\n{stderr}");
        assert_eq!(stdout.lines().last(), Some("10"), "{file_name} printed:\n{stdout}");
    }
}
