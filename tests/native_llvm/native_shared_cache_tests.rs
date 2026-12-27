//! Natively, two programs built into one cache, as every program in a
//! project is. Each module's object is cached by its own key, so a later
//! program links objects an earlier one compiled (KI-145).

#![cfg(feature = "llvm")]

use std::process::Command;

use crate::support::scratch;
use scratch::Scratch;

/// Imports `Flow.Result` alongside `Flow.Channel`, so the cached
/// `Flow.Result` object is compiled in a program other than `SECOND`.
const FIRST: &str = r"import Flow.Channel as C
import Flow.Result as R

fn main() with IO {
    print(1)
}
";

const SECOND: &str = r#"import Flow.Fs as Fs

fn main() with IO {
    let _ = Fs.write_file("f.txt", "payload")
    println(Fs.read_file_or("f.txt", "MISSING"))
}
"#;

/// What `file` printed when built natively on `scratch`'s cache.
fn run_native(scratch: &Scratch, file: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_flux"))
        .current_dir(scratch.path())
        .arg(file)
        .arg("--native")
        .args(scratch.cache_args())
        .env("NO_COLOR", "1")
        .envs([scratch::NO_VERIFY_EACH])
        .output()
        .expect("run flux");
    assert!(
        output.status.success(),
        "flux {file} failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

/// The cache keys for a checked build agree between the stage that loads
/// interfaces and the one that saves them, so an edit costs one module from the
/// very next build. Under `-g` they differ and it takes three more (KI-166).
#[test]
fn an_edit_recompiles_only_the_edited_file_on_the_next_build() {
    let scratch = Scratch::new("edit-one-file");
    let build = |source: &str| {
        scratch.write("program.flx", source);
        let output = Command::new(env!("CARGO_BIN_EXE_flux"))
            .current_dir(scratch.path())
            .args(["program.flx", "--native"])
            .args(scratch.cache_args())
            .env("NO_COLOR", "1")
            .env_remove("FLUX_AETHER_VERIFY")
            .envs([scratch::NO_VERIFY_EACH])
            .output()
            .expect("run flux");
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{stderr}");
        stderr
    };
    build("fn main() with IO {\n    print(1)\n}\n");
    let stderr = build("fn main() with IO {\n    print(2)\n}\n");
    let compiled: Vec<&str> =
        stderr.lines().filter(|line| line.contains("] Compiling  ")).collect();
    assert_eq!(compiled.len(), 1, "{stderr}");
    assert!(compiled[0].ends_with("Compiling  program"), "{stderr}");
}

/// Nothing is compiled after the undo, because every object is still in the
/// cache from the first run, and the second run's binary was used (KI-360).
#[test]
fn undoing_an_edit_runs_the_first_program_again_ki360() {
    let scratch = Scratch::new("undo-edit");
    let printed = ["1", "2", "1"].map(|n| {
        scratch.write("program.flx", &format!("fn main() with IO {{ print({n}) }}\n"));
        run_native(&scratch, "program.flx")
    });
    assert_eq!(printed, ["1\n", "2\n", "1\n"]);
}

/// The cached binary is named by its file, so two programs that share a file
/// name and a cache ran whichever was linked last (KI-360).
#[test]
fn two_files_of_one_name_do_not_share_a_binary_ki360() {
    let scratch = Scratch::new("one-file-name");
    scratch.write("a/main.flx", "fn main() with IO { print(\"a\") }\n");
    scratch.write("b/main.flx", "fn main() with IO { print(\"b\") }\n");
    let printed = ["a", "b", "a", "b"].map(|dir| run_native(&scratch, &format!("{dir}/main.flx")));
    assert_eq!(printed, ["\"a\"\n", "\"b\"\n", "\"a\"\n", "\"b\"\n"]);
}

/// The record of a link was named by the binary's real path, which has no
/// answer before the first link, so the second run linked again. On Windows
/// that is every path, since a real path there starts with `\\?\`.
#[cfg(unix)]
#[test]
fn a_second_run_through_a_symlinked_folder_links_nothing() {
    let scratch = Scratch::new("symlinked-cache");
    scratch.write("real/app.flx", "fn main() with IO { print(1) }\n");
    let link = scratch.join("link");
    std::os::unix::fs::symlink(scratch.join("real"), &link).expect("symlink");
    let run = || {
        let output = Command::new(env!("CARGO_BIN_EXE_flux"))
            .current_dir(scratch.path())
            .args(["link/app.flx", "--native", "--verbose", "--cache-dir"])
            .arg(link.join("cache"))
            .env("NO_COLOR", "1")
            .envs([scratch::NO_VERIFY_EACH])
            .output()
            .expect("run flux");
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{stderr}");
        stderr
    };
    run();
    let stderr = run();
    assert!(stderr.contains("binary up-to-date"), "{stderr}");
}

/// `v` is the imported module's highest binder, so the temporary holding the
/// indexed value used to get the same id, and clang rejected the module as
/// broken (KI-167).
#[test]
fn a_module_ending_in_a_match_on_a_temporary_builds_ki167() {
    let scratch = Scratch::new("module-temporary");
    scratch.write(
        "Shared.flx",
        r"module Shared {
    public fn at(arr, idx) {
        match arr[idx] {
            Some(v) -> v,
            _ -> [],
        }
    }
}
",
    );
    scratch.write(
        "program.flx",
        r"import Shared

fn main() with IO {
    print(Shared.at([|[1, 2], [3, 4, 5]|], 1))
}
",
    );
    assert_eq!(run_native(&scratch, "program.flx").trim(), "[3, 4, 5]");
}

#[test]
fn a_program_reads_its_file_after_another_built_the_stdlib() {
    let scratch = Scratch::new("shared-cache");
    scratch.write("first.flx", FIRST);
    scratch.write("second.flx", SECOND);
    run_native(&scratch, "first.flx");
    assert_eq!(run_native(&scratch, "second.flx").trim(), "\"payload\"");
}

/// Two programs that import different modules compile the ones they share to
/// the same objects. Whatever differs is a fact about the program, which the
/// next program to link the object doesn't share (KI-145).
#[test]
#[cfg_attr(windows, ignore = "a COFF object carries the time it was made")]
fn a_module_compiles_to_the_same_object_in_any_program_ki145() {
    let objects = |name: &str, source: &str| {
        let scratch = Scratch::new(name);
        scratch.write("program.flx", source);
        run_native(&scratch, "program.flx");
        let mut objects = std::collections::BTreeMap::new();
        for entry in std::fs::read_dir(scratch.cache_dir().join("native")).expect("a cache") {
            let path = entry.expect("an entry").path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.ends_with(".o") && !name.starts_with("program-") {
                objects.insert(name, std::fs::read(&path).expect("an object"));
            }
        }
        objects
    };
    let first = objects("same-object-first", FIRST);
    let second = objects(
        "same-object-second",
        "import Flow.Fs as Fs\nimport Flow.Channel as C\n\ntype Fruit = Apple | Pear(Int)\n\n\
         fn main() with IO { print(Pear(1)) }\n",
    );
    let shared: Vec<&String> = first.keys().filter(|name| second.contains_key(*name)).collect();
    assert!(shared.iter().any(|name| name.starts_with("Result-")), "{shared:?}");
    let differ: Vec<&&String> =
        shared.iter().filter(|name| first[**name] != second[**name]).collect();
    assert!(differ.is_empty(), "these depend on the program: {differ:?}");
}

/// The names lived in the first module with a type, here `Flow.Result`. From
/// the stdlib's archive the linker took the runtime's empty table instead, and
/// the program printed `[<adt tag=5>, <adt tag=6>(1)]` (KI-356).
#[test]
fn a_program_prints_its_own_constructors_beside_a_stdlib_type_ki356() {
    let scratch = Scratch::new("constructor-names-stdlib");
    let program = |types: &str, list: &str| {
        format!(
            "import Flow.Result as R\n\ntype T = {types}\n\nfn main() with IO {{ print({list}) }}\n"
        )
    };
    scratch.write("first.flx", &program("Apple | Pear(Int)", "[Apple, Pear(1)]"));
    scratch.write("second.flx", &program("Red | Green(Int)", "[Red, Green(1)]"));
    assert_eq!(run_native(&scratch, "first.flx").trim(), "[Apple, Pear(1)]");
    assert_eq!(run_native(&scratch, "second.flx").trim(), "[Red, Green(1)]");
}

/// As above, with the names in a module of the project, whose object the
/// linker takes as it is: the second program's names were the first one's
/// (KI-356).
#[test]
fn a_program_prints_its_own_constructors_beside_a_shared_module_ki356() {
    let scratch = Scratch::new("constructor-names-module");
    scratch.write("Shared.flx", "module Shared {\n    public data Box { Box(Int) }\n}\n");
    let program = |types: &str, list: &str| {
        format!("import Shared\n\ntype T = {types}\n\nfn main() with IO {{ print({list}) }}\n")
    };
    scratch.write("first.flx", &program("Apple | Pear(Int)", "[Apple, Pear(1)]"));
    scratch.write("second.flx", &program("Red | Green(Int)", "[Red, Green(1)]"));
    assert_eq!(run_native(&scratch, "first.flx").trim(), "[Apple, Pear(1)]");
    assert_eq!(run_native(&scratch, "second.flx").trim(), "[Red, Green(1)]");
}

/// `Shapes.Point` stores its Floats raw in `first.flx`. `second.flx` has a
/// `Point` of Ints, so it reads both as boxed, and reusing the `Shapes` object
/// of `first.flx` made it follow a Float's bits as a pointer (KI-357).
#[test]
fn a_shared_constructor_name_rebuilds_a_module_with_raw_floats_ki357() {
    let scratch = Scratch::new("raw-floats-clash");
    scratch.write(
        "Shapes.flx",
        r"module Shapes {
    public data Shape { Point { x: Float, y: Float } }

    public fn make(x: Float) -> Shape { Point { x: x, y: x + 1.0 } }
}
",
    );
    scratch
        .write("first.flx", "import Shapes\n\nfn main() with IO { print(Shapes.make(2.5).y) }\n");
    scratch.write(
        "second.flx",
        r"import Shapes

type Cell = Point(Int, Int)

fn total(c: Cell) -> Int { match c { Point(a, b) -> a + b } }

fn main() with IO {
    print(total(Point(1, 2)))
    print(Shapes.make(2.5).y)
}
",
    );
    assert_eq!(run_native(&scratch, "first.flx").trim(), "3.5");
    assert_eq!(run_native(&scratch, "second.flx").trim(), "3\n3.5");
    assert_eq!(run_native(&scratch, "first.flx").trim(), "3.5");
}

/// `main.flx` never imports `Lib`, which declares `Point`. Swapping the fields
/// moves `px`, so reusing main's object would print 9 with no error (KI-344).
#[test]
fn a_type_reached_through_a_module_rebuilds_its_reader_ki344() {
    let scratch = Scratch::new("ki344-type-through-module");
    let write_lib = |fields: &str| {
        scratch.write(
            "Lib.flx",
            &format!(
                "module Lib {{\n    public data Point {{ Point {{ {fields} }} }}\n    \
                 public fn point() -> Point {{ Point {{ px: 8, py: 9 }} }}\n}}\n"
            ),
        );
    };
    scratch.write("Mid.flx", "import Lib\nmodule Mid { public fn point() { Lib.point() } }\n");
    scratch.write("main.flx", "import Mid\nfn main() with IO { print(Mid.point().px) }\n");
    scratch.write("other.flx", "import Mid\nfn main() with IO { print(Mid.point().py) }\n");

    write_lib("px: Int, py: Int");
    assert_eq!(run_native(&scratch, "main.flx").trim(), "8");
    write_lib("py: Int, px: Int");
    assert_eq!(run_native(&scratch, "main.flx").trim(), "8");

    // Another program rebuilds `Lib` and `Mid` first, so `main` finds
    // them already up to date and has only their fingerprints to go by.
    write_lib("px: Int, py: Int");
    assert_eq!(run_native(&scratch, "other.flx").trim(), "9");
    assert_eq!(run_native(&scratch, "main.flx").trim(), "8");
}

/// `main.flx` compares two values of a type two modules away. Derived, the
/// comparison is the built-in one and is compiled into `main`; written by
/// hand, it is a call of the instance's method (KI-353).
#[test]
fn an_instance_reached_through_a_module_rebuilds_its_user_ki353() {
    let scratch = Scratch::new("ki353-instance-through-module");
    let write_lib = |deriving: &str, instance: &str| {
        scratch.write(
            "Lib.flx",
            &format!(
                "module Lib {{\n    public data Point {{ Point {{ px: Int, py: Int }} }} {deriving}\n    \
                 {instance}\n    public fn point(y: Int) -> Point {{ Point {{ px: 8, py: y }} }}\n}}\n"
            ),
        );
    };
    let derived = || write_lib("deriving (Eq)", "");
    let written = || {
        write_lib(
            "",
            "public instance Eq<Point> { fn eq(a, b) { a.px == b.px } fn neq(a, b) { a.px != b.px } }",
        )
    };
    scratch
        .write("Mid.flx", "import Lib\nmodule Mid { public fn point(y: Int) { Lib.point(y) } }\n");
    let program = "import Mid\nfn main() with IO { print(Mid.point(1) == Mid.point(2)) }\n";
    scratch.write("main.flx", program);
    scratch.write("other.flx", program);
    let run = |file: &str| run_native(&scratch, file).trim().to_string();

    derived();
    assert_eq!(run("main.flx"), "false");
    written();
    assert_eq!(run("main.flx"), "true", "main must be rebuilt when the instance changes");

    // Another program rebuilds `Lib` and `Mid` first, so `main` finds
    // them already up to date and has only their fingerprints to go by.
    derived();
    assert_eq!(run("other.flx"), "false");
    assert_eq!(run("main.flx"), "false", "main must be rebuilt after another program's build");
}

/// Each scratch's seeded cache is its own copy of the stdlib template, and
/// the copy keeps the stdlib archive no older than its members, which is
/// what lets a build trust the archive instead of making it again.
#[test]
fn a_seeded_cache_is_a_private_copy_that_keeps_the_archive_current() {
    let first = Scratch::new("seeded-first");
    let second = Scratch::new("seeded-second");
    first.seeded_cache_args();
    second.seeded_cache_args();
    let native = |scratch: &Scratch| scratch.cache_dir().join("native");
    let modified = |path: &std::path::Path| {
        std::fs::metadata(path).and_then(|metadata| metadata.modified()).expect("an mtime")
    };
    let archive = native(&first).join("libflux_std_O0.a");
    assert!(archive.exists(), "the seeded cache has no stdlib archive");
    for entry in std::fs::read_dir(native(&first)).expect("the native cache") {
        let member = entry.expect("an entry").path();
        if member.extension().is_some_and(|ext| ext == "o" || ext == "obj") {
            assert!(modified(&member) <= modified(&archive), "{} is newer", member.display());
        }
    }
    std::fs::remove_dir_all(first.cache_dir()).expect("remove the first cache");
    assert!(native(&second).join("libflux_std_O0.a").exists(), "the caches are shared");
}

/// The runners take the seeded cache by default; `no_cache()` keeps the
/// `--no-cache` path, and both print the same, on the VM and natively.
#[test]
fn a_fixture_prints_the_same_with_and_without_the_cache() {
    use crate::support::flux_runner::flux_file;
    let fixture = "tests/parity/adt_either_match.flx";
    for native in [false, true] {
        let run = |no_cache: bool| {
            let run = flux_file(fixture);
            let run = if native { run.native() } else { run };
            let ran = if no_cache { run.no_cache() } else { run }.run();
            assert!(ran.success, "{fixture} failed:\n{}", ran.stderr);
            ran.stdout
        };
        assert_eq!(run(false), run(true), "native: {native}");
    }
}

/// The support object is compiler output, so a build by another compiler must
/// not link the one this cache holds. `FLUX_BUILD_ID` stands in for a rebuilt
/// compiler, as in the KI-079 tests (KI-197).
#[test]
fn another_compiler_build_does_not_link_the_cached_support_object_ki197() {
    let scratch = Scratch::new("support-object-build-id");
    scratch.write("main.flx", "fn main() with IO {\n    print(1)\n}\n");
    let native_dir = scratch.cache_dir().join("native");
    let support_objects = || -> Vec<(std::path::PathBuf, std::time::SystemTime)> {
        std::fs::read_dir(&native_dir)
            .expect("native cache dir")
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("flux_support"))
            .map(|entry| (entry.path(), entry.metadata().and_then(|m| m.modified()).unwrap()))
            .collect()
    };
    let build = |build_id: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_flux"))
            .current_dir(scratch.path())
            .args(["main.flx", "--native"])
            .args(scratch.cache_args())
            .env("FLUX_BUILD_ID", build_id)
            .env("FLUX_HOME", scratch.join("flux-home"))
            .env("NO_COLOR", "1")
            .envs([scratch::NO_VERIFY_EACH])
            .output()
            .expect("run flux");
        assert!(
            output.status.success(),
            "flux under {build_id} failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };

    build("build-a");
    let after_a = support_objects();
    assert!(!after_a.is_empty(), "build-a cached no support object");
    build("build-b");
    let after_b = support_objects();
    assert!(
        after_b.iter().any(|object| !after_a.contains(object)),
        "build-b linked the support object build-a wrote: {after_b:?}"
    );
}

/// `Logs` performed the number the first program gave `Log`, which the second
/// program handled under another number (KI-359).
#[test]
fn a_program_handles_an_effect_of_a_shared_module_ki359() {
    let scratch = Scratch::new("shared-cache-effect");
    scratch.write(
        "Logs.flx",
        r"module Logs {
    effect Log { emit: String -> Int }

    public fn note(s: String) -> Int with Log { perform Log.emit(s) }
}
",
    );
    scratch.write(
        "first.flx",
        r#"import Logs exposing (..)

fn main() with IO { print(Logs.note("a") handle Log { emit(resume, s) -> resume(1) }) }
"#,
    );
    scratch.write(
        "second.flx",
        r#"import Flow.Fs as Fs
import Logs exposing (..)

type Fruit = Apple | Pear(Int)

fn main() with IO {
    let fruit = Pear(3)
    print(fruit)
    print(Logs.note("a") handle Log { emit(resume, s) -> resume(2) })
}
"#,
    );
    assert_eq!(run_native(&scratch, "first.flx").trim(), "1");
    assert_eq!(run_native(&scratch, "second.flx").trim(), "Pear(3)\n2");
}

/// `Aelm` and `Fiyy` hash to the same tag, so natively a value of one could be
/// taken for the other. The VM compares names and runs the program (KI-145).
#[test]
fn two_constructors_with_one_tag_are_an_error_ki145() {
    let scratch = Scratch::new("tag-clash");
    scratch.write(
        "clash.flx",
        "type Fruit = Aelm | Fiyy(Int)\n\nfn main() with IO { print(Fiyy(1)) }\n",
    );
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_flux"))
            .current_dir(scratch.path())
            .arg("clash.flx")
            .args(args)
            .args(scratch.seeded_cache_args())
            .env("NO_COLOR", "1")
            .output()
            .expect("run flux")
    };
    assert_eq!(String::from_utf8_lossy(&run(&[]).stdout).trim(), "Fiyy(1)");
    let native = run(&["--native"]);
    let stderr = String::from_utf8_lossy(&native.stderr);
    assert!(!native.status.success(), "{stderr}");
    for part in ["E493", "`Aelm`", "`Fiyy`", "Rename one of them"] {
        assert!(stderr.contains(part), "no {part}:\n{stderr}");
    }
}
