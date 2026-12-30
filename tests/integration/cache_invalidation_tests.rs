//! Regression tests for cache invalidation behavior.
//!
//! Verifies that private changes preserve dependent caches (interface
//! fingerprint unchanged) and public changes invalidate them (interface
//! fingerprint changed).

use std::path::Path;
use std::process::Command;

use crate::support::scratch;
use scratch::Scratch;

use flux::{
    bytecode::bytecode_cache::hash_bytes,
    compiler::{Compiler, module_interface},
    syntax::{lexer::Lexer, parser::Parser},
    types::module_interface::{DependencyFingerprint, ModuleInterface},
};

#[test]
fn semantic_config_hash_is_default_eliding_and_optimize_aware() {
    let default = module_interface::compute_semantic_config_hash(false, false);
    let default_document = hash_bytes(b"");
    let optimized = module_interface::compute_semantic_config_hash(false, true);
    let strict = module_interface::compute_semantic_config_hash(true, false);

    assert_eq!(default, default_document);
    assert_ne!(default, optimized);
    assert_ne!(default, strict);
    assert_ne!(optimized, strict);
}

/// `-g` keys its own compiled artifacts (proposal 0188), while a run without
/// it keeps the keys every existing cache was written under. Interfaces do
/// not depend on the debug level.
#[test]
fn artifact_config_hash_keys_each_debug_level() {
    use flux::debuginfo::DebugLevel;
    let default = module_interface::compute_artifact_config_hash(false, false, DebugLevel::None);
    let full = module_interface::compute_artifact_config_hash(false, false, DebugLevel::Full);
    let optimized_full =
        module_interface::compute_artifact_config_hash(false, true, DebugLevel::Full);

    assert_eq!(default, hash_bytes(b""));
    assert_eq!(
        module_interface::compute_artifact_config_hash(true, true, DebugLevel::None),
        module_interface::compute_semantic_config_hash(true, true),
        "without -g the artifact and semantic hashes must agree"
    );
    assert_ne!(default, full);
    assert_ne!(full, optimized_full);
}

fn compile_and_build_interface(source: &str) -> ModuleInterface {
    build_interface_importing(source, Vec::new())
}

fn build_interface_importing(
    source: &str,
    dependencies: Vec<DependencyFingerprint>,
) -> ModuleInterface {
    let lexer = Lexer::new(source);
    let mut parser = Parser::new(lexer);
    let program = parser.parse_program();
    let interner = parser.take_interner();

    let mut compiler = Compiler::new_with_interner("test.flx".to_string(), interner);
    compiler.compile_with_opts(&program, false, false).expect("compilation should succeed");

    let source_hash = flux::bytecode::bytecode_cache::hash_bytes(source.as_bytes());
    let config_hash = module_interface::compute_semantic_config_hash(false, false);

    let core = compiler
        .lower_aether_report_program(&program, false)
        .expect("Core lowering should succeed");
    let exported_runtime_contracts = compiler.exported_runtime_contracts();

    module_interface::build_interface(
        "Test",
        compiler.interner.intern("Test"),
        &source_hash,
        &config_hash,
        core.as_core(),
        compiler.cached_member_schemes(),
        &exported_runtime_contracts,
        &compiler.module_function_visibility,
        Some(compiler.class_env()),
        dependencies,
        &compiler.interner,
        Some(&program),
    )
}

#[test]
fn private_body_change_preserves_interface_fingerprint() {
    let v1 = r#"
        module Test {
            fn helper(x) { x + 1 }
            public fn answer() -> Int { helper(41) }
        }
    "#;
    let v2 = r#"
        module Test {
            fn helper(x) { 40 + 2 }
            public fn answer() -> Int { helper(0) }
        }
    "#;

    let iface1 = compile_and_build_interface(v1);
    let iface2 = compile_and_build_interface(v2);

    assert_eq!(
        iface1.interface_fingerprint, iface2.interface_fingerprint,
        "private body change should not change interface fingerprint"
    );
    assert!(!module_interface::module_interface_changed(&iface1, &iface2));
}

#[test]
fn new_public_export_changes_interface_fingerprint() {
    let v1 = r#"
        module Test {
            public fn answer() -> Int { 42 }
        }
    "#;
    let v2 = r#"
        module Test {
            public fn answer() -> Int { 42 }
            public fn bonus() -> Int { 99 }
        }
    "#;

    let iface1 = compile_and_build_interface(v1);
    let iface2 = compile_and_build_interface(v2);

    assert_ne!(
        iface1.interface_fingerprint, iface2.interface_fingerprint,
        "new public export should change interface fingerprint"
    );
    assert!(module_interface::module_interface_changed(&iface1, &iface2));
}

#[test]
fn removed_public_export_changes_interface_fingerprint() {
    let v1 = r#"
        module Test {
            public fn answer() -> Int { 42 }
            public fn bonus() -> Int { 99 }
        }
    "#;
    let v2 = r#"
        module Test {
            public fn answer() -> Int { 42 }
        }
    "#;

    let iface1 = compile_and_build_interface(v1);
    let iface2 = compile_and_build_interface(v2);

    assert_ne!(
        iface1.interface_fingerprint, iface2.interface_fingerprint,
        "removed public export should change interface fingerprint"
    );
    assert!(module_interface::module_interface_changed(&iface1, &iface2));
}

#[test]
fn private_to_public_changes_interface_fingerprint() {
    let v1 = r#"
        module Test {
            fn helper() -> Int { 42 }
            public fn answer() -> Int { 1 }
        }
    "#;
    let v2 = r#"
        module Test {
            public fn helper() -> Int { 42 }
            public fn answer() -> Int { 1 }
        }
    "#;

    let iface1 = compile_and_build_interface(v1);
    let iface2 = compile_and_build_interface(v2);

    assert_ne!(
        iface1.interface_fingerprint, iface2.interface_fingerprint,
        "making a private function public should change interface fingerprint"
    );
}

#[test]
fn comment_only_change_preserves_interface_fingerprint() {
    let v1 = r#"
        module Test {
            public fn answer() -> Int { 42 }
        }
    "#;
    let v2 = r#"
        // This is a comment
        module Test {
            // Another comment
            public fn answer() -> Int { 42 }
        }
    "#;

    let iface1 = compile_and_build_interface(v1);
    let iface2 = compile_and_build_interface(v2);

    assert_eq!(
        iface1.interface_fingerprint, iface2.interface_fingerprint,
        "comment-only changes should not change interface fingerprint"
    );
}

#[test]
fn private_helper_added_preserves_interface_fingerprint() {
    let v1 = r#"
        module Test {
            public fn answer() -> Int { 42 }
        }
    "#;
    let v2 = r#"
        module Test {
            fn unused_helper() -> Int { 99 }
            public fn answer() -> Int { 42 }
        }
    "#;

    let iface1 = compile_and_build_interface(v1);
    let iface2 = compile_and_build_interface(v2);

    assert_eq!(
        iface1.interface_fingerprint, iface2.interface_fingerprint,
        "adding a private helper should not change interface fingerprint"
    );
}

/// A cache entry written by one build of the compiler must not be reused by a
/// different build of the same version — see KI-079.
///
/// `FLUX_BUILD_ID` stands in for the executable fingerprint the compiler
/// normally derives from its own binary: a test cannot rebuild the compiler,
/// but pinning the identity exercises the same key.
#[test]
fn a_debug_build_does_not_reuse_modules_cached_without_debug() {
    let scratch = Scratch::new("debug-level-cache");
    let program = scratch.write("main.flx", "fn main() with IO { print(\"hi\") }\n");
    let home = scratch.join("flux-home");

    let run = |extra: &[&str]| -> String {
        let output = Command::new(Path::new(env!("CARGO_BIN_EXE_flux")))
            .arg(&program)
            .args(extra)
            .args(scratch.cache_args())
            .env("FLUX_HOME", &home)
            .envs([scratch::NO_VERIFY_EACH])
            .output()
            .expect("run flux");
        assert!(
            output.status.success(),
            "flux {extra:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    };

    run(&[]);
    let debug = run(&["-g"]);
    assert!(
        debug.contains("Compiling  main"),
        "a -g run must not reuse a module cached without -g, got:\n{debug}"
    );
    let debug_again = run(&["-g"]);
    assert!(
        debug_again.contains("Cached     main"),
        "a -g run should reuse its own cache, got:\n{debug_again}"
    );
    // Not asserted: that a plain run after a -g run reuses `main`. The -g run
    // recompiles the dependencies, and an interface fingerprint is not stable
    // across rebuilds of the same source, so `main` sees its dependencies'
    // interfaces as changed. That instability predates the debug level.
}

#[test]
fn a_different_compiler_build_does_not_reuse_cached_modules() {
    let scratch = Scratch::new("ki079-build-id");
    let program = scratch.write("main.flx", "fn main() with IO { print(\"hi\") }\n");
    let home = scratch.join("flux-home");

    let run = |build_id: &str| -> String {
        let output = Command::new(Path::new(env!("CARGO_BIN_EXE_flux")))
            .arg(&program)
            .args(scratch.cache_args())
            .env("FLUX_BUILD_ID", build_id)
            .env("FLUX_HOME", &home)
            .envs([scratch::NO_VERIFY_EACH])
            .output()
            .expect("run flux");
        assert!(
            output.status.success(),
            "flux failed under build {build_id}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    };

    run("build-a");
    let warm = run("build-a");
    assert!(
        warm.contains("Cached     main"),
        "the same build should reuse its own cache, got:\n{warm}"
    );

    let other_build = run("build-b");
    assert!(
        other_build.contains("Compiling  main"),
        "a different build must recompile rather than reuse, got:\n{other_build}"
    );
}

/// A type changes the fingerprint of every module it can be reached through.
/// A function changes only its own module's, so an edit to one still
/// rebuilds no further than the modules that import it (KI-344).
#[test]
fn only_a_changed_type_changes_a_dependents_fingerprint_ki344() {
    let lib = |fields: &str, function: &str| {
        compile_and_build_interface(&format!(
            "module Test {{\n    public data Point {{ Point {{ {fields} }} }}\n    {function}\n}}\n"
        ))
    };
    let importer = |lib: &ModuleInterface| {
        build_interface_importing(
            "module Test {\n    public fn one() -> Int { 1 }\n}\n",
            vec![DependencyFingerprint {
                module_name: "Lib".to_string(),
                source_path: "Lib.flx".to_string(),
                interface_fingerprint: lib.interface_fingerprint.clone(),
                types_fingerprint: lib.types_fingerprint.clone(),
            }],
        )
        .interface_fingerprint
    };

    let before = lib("px: Int, py: Int", "public fn f(x: Int) -> Int { x }");
    let moved = lib("py: Int, px: Int", "public fn f(x: Int) -> Int { x }");
    let function = lib("px: Int, py: Int", "public fn f(x: Int) -> Bool { x > 0 }");

    assert_ne!(importer(&before), importer(&moved), "a moved field must reach the importer");
    assert_ne!(before.interface_fingerprint, function.interface_fingerprint);
    assert_eq!(importer(&before), importer(&function), "a function must stop at its module");
}

/// `main.flx` reads a field of `Point` and never imports `Lib`, which
/// declares it. Swapping the fields moves `px`, so a cached `main` that is
/// reused reads `py` and prints 9, with no error (KI-344).
#[test]
fn a_type_reached_through_a_module_rebuilds_its_reader_ki344() {
    let scratch = Scratch::new("ki344-type-through-module");
    let home = scratch.join("flux-home");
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
    let run = |file: &str| -> String {
        let output = Command::new(Path::new(env!("CARGO_BIN_EXE_flux")))
            .arg(scratch.join(file))
            .args(scratch.cache_args())
            .env("FLUX_HOME", &home)
            .envs([scratch::NO_VERIFY_EACH])
            .output()
            .expect("run flux");
        assert!(
            output.status.success(),
            "flux {file} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    };

    write_lib("px: Int, py: Int");
    assert_eq!(run("main.flx"), "8");
    write_lib("py: Int, px: Int");
    assert_eq!(run("main.flx"), "8", "main must be rebuilt when the fields move");

    // Another program rebuilds `Lib` and `Mid` first, so `main` finds
    // them already up to date and has only their fingerprints to go by.
    write_lib("px: Int, py: Int");
    assert_eq!(run("other.flx"), "9");
    assert_eq!(run("main.flx"), "8", "main must be rebuilt after another program's build");
}

/// `main.flx` compares two values of a type two modules away. Derived, the
/// comparison is the built-in one and is compiled into `main`; written by
/// hand, it is a call of the instance's method (KI-353).
#[test]
fn an_instance_reached_through_a_module_rebuilds_its_user_ki353() {
    let scratch = Scratch::new("ki353-instance-through-module");
    let home = scratch.join("flux-home");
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
    let run = |file: &str| -> String {
        let output = Command::new(Path::new(env!("CARGO_BIN_EXE_flux")))
            .arg(scratch.join(file))
            .args(scratch.cache_args())
            .env("FLUX_HOME", &home)
            .envs([scratch::NO_VERIFY_EACH])
            .output()
            .expect("run flux");
        assert!(
            output.status.success(),
            "flux {file} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    };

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

/// A program on disk with its own cache, for comparing a cached start with a
/// build from nothing.
struct CachedStart {
    scratch: Scratch,
}

const START_MAIN: &str = "import Lib\nfn main() with IO { print(Lib.shown(4)) }\n";
const START_LIB: &str =
    "import Base\nmodule Lib {\n    public fn shown(n: Int) -> Int { Base.twice(n) + 1 }\n}\n";
const START_BASE: &str = "module Base {\n    public fn twice(n: Int) -> Int { n * 2 }\n}\n";

impl CachedStart {
    /// Writes `main.flx`, `Lib.flx` and `Base.flx`, and runs the program until
    /// it starts from the cache. `extra/` is a second module root.
    fn new(label: &str) -> Self {
        let start = Self { scratch: Scratch::new(label) };
        start.write("main.flx", START_MAIN);
        start.write("Lib.flx", START_LIB);
        start.write("Base.flx", START_BASE);
        start.write("extra/README", "");
        start.warm_up(&[]);
        start
    }

    fn write(&self, name: &str, source: &str) {
        self.scratch.write(name, source);
    }

    fn remove(&self, name: &str) {
        std::fs::remove_file(self.scratch.join(name)).expect("remove a module");
    }

    fn warm_up(&self, flags: &[&str]) {
        self.run_with_cache("warm", flags);
        let (_, stderr, _) = self.run_with_cache("warm", flags);
        assert!(stderr.contains("Cached     main"), "main isn't cached:\n{stderr}");
        assert!(!stderr.contains("Compiling  "), "not all modules are cached:\n{stderr}");
    }

    fn run_with_cache(&self, cache: &str, flags: &[&str]) -> (String, String, Option<i32>) {
        let output = Command::new(Path::new(env!("CARGO_BIN_EXE_flux")))
            .arg(self.scratch.join("main.flx"))
            .args(flags)
            .arg("--root")
            .arg(self.scratch.join("extra"))
            .arg("--cache-dir")
            .arg(self.scratch.join(&format!("cache-{cache}")))
            .env("FLUX_HOME", self.scratch.join(&format!("home-{cache}")))
            .envs([scratch::NO_VERIFY_EACH])
            .output()
            .expect("run flux");
        (
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
            output.status.code(),
        )
    }

    /// Runs the program from the warm cache and from an empty one, twice each
    /// time, and returns what they all print, without the progress lines.
    #[track_caller]
    fn run(&self, flags: &[&str]) -> String {
        for dir in ["cache-fresh", "home-fresh"] {
            let _ = std::fs::remove_dir_all(self.scratch.join(dir));
        }
        let shown = |cache: &str| {
            let (stdout, stderr, code) = self.run_with_cache(cache, flags);
            let messages: Vec<&str> =
                stderr.lines().filter(|line| !line.starts_with('[')).collect();
            format!("{stdout}{}\nexit {code:?}", messages.join("\n"))
        };
        let fresh = shown("fresh");
        assert_eq!(shown("warm"), fresh, "the warm cache changed what the program prints");
        assert_eq!(shown("warm"), fresh, "the second warm run printed something else");
        fresh
    }
}

#[test]
fn a_cached_start_sees_an_edited_import_of_an_import() {
    let start = CachedStart::new("cached-start-edit");
    assert!(start.run(&[]).starts_with("9\n"));

    start.write("Base.flx", &START_BASE.replace("n * 2", "n * 3"));
    assert!(start.run(&[]).starts_with("13\n"));

    start.write("Base.flx", START_BASE);
    assert!(start.run(&[]).starts_with("9\n"));
}

#[test]
fn a_cached_start_reports_a_deleted_import_of_an_import() {
    let start = CachedStart::new("cached-start-delete");
    start.remove("Base.flx");
    let shown = start.run(&[]);
    assert!(shown.contains("Base") && !shown.contains("exit Some(0)"), "{shown}");
}

#[test]
fn a_cached_start_reports_an_import_that_has_become_ambiguous() {
    let start = CachedStart::new("cached-start-ambiguous");
    start.write("extra/Base.flx", START_BASE);
    let shown = start.run(&[]);
    assert!(shown.contains("Duplicate module declaration: `Base`"), "{shown}");
    assert!(!shown.contains("exit Some(0)"), "{shown}");
}

#[test]
fn a_cached_start_follows_a_module_moved_to_another_root() {
    let start = CachedStart::new("cached-start-moved");
    start.remove("Base.flx");
    start.write("extra/Base.flx", &START_BASE.replace("n * 2", "n * 5"));
    assert!(start.run(&[]).starts_with("21\n"));

    start.remove("extra/Base.flx");
    start.write("Base.flx", START_BASE);
    assert!(start.run(&[]).starts_with("9\n"));
}

#[test]
fn a_cached_start_reports_a_new_import_cycle() {
    let start = CachedStart::new("cached-start-cycle");
    start.write("Base.flx", &format!("import Lib\n{START_BASE}"));
    let shown = start.run(&[]);
    assert!(shown.contains("cycle") || shown.contains("Cycle"), "{shown}");
}

#[test]
fn a_cached_start_keeps_each_settings_modules_apart() {
    let start = CachedStart::new("cached-start-settings");
    // Unannotated, which only `--strict` rejects.
    start.write("Base.flx", "module Base {\n    public fn twice(n) { n * 2 }\n}\n");
    assert!(start.run(&[]).starts_with("9\n"));
    assert!(!start.run(&["--strict"]).contains("exit Some(0)"));
    assert!(start.run(&["-O"]).starts_with("9\n"));
    assert!(start.run(&["-g"]).starts_with("9\n"));
    assert!(start.run(&[]).starts_with("9\n"));
}

#[test]
fn a_cached_start_rebuilds_what_it_cannot_read() {
    let start = CachedStart::new("cached-start-corrupt");
    for (folder, extension) in [("interfaces", "flxi"), ("vm", "fxm")] {
        let mut damaged = 0;
        let mut folders = vec![start.scratch.join("cache-warm").join(folder)];
        while let Some(folder) = folders.pop() {
            for file in std::fs::read_dir(folder).unwrap() {
                let path = file.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|found| found == extension) {
                    let bytes = std::fs::read(&path).unwrap();
                    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
                    damaged += 1;
                }
            }
        }
        assert!(damaged > 3, "found {damaged} .{extension} files to damage");
        assert!(start.run(&[]).starts_with("9\n"));
    }
}

/// Names are interned afresh when nothing is parsed, so an effect declared in
/// one module, performed in a second and handled in a third must still meet.
#[test]
fn a_cached_start_links_effects_across_modules() {
    let start = CachedStart::new("cached-start-effects");
    start.write(
        "Base.flx",
        "module Base {\n    effect Ask { ask: () -> Int }\n    \
         public fn twice() -> Int with Ask { perform Ask.ask() * 2 }\n}\n",
    );
    start.write(
        "Lib.flx",
        "import Base\nmodule Lib {\n    \
         public fn shown(n: Int) -> Int {\n        \
         Base.twice() + 1 handle Ask { ask(resume) -> resume(n) }\n    }\n}\n",
    );
    let shown = start.run(&[]);
    assert!(shown.starts_with("9\n"), "{shown}");
}
