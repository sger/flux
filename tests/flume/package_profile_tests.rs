//! A package's build profile: the program `flux build` leaves behind, and what
//! a profile may and may not change.

use std::path::Path;
use std::process::{Command, Output};

use crate::support::scratch;
use scratch::{NO_VERIFY_EACH, Scratch};

/// Runs `flux` in `cwd`, on the package's own cache, as a user would. The
/// store is private too: a module another test compiled would count as cached.
fn flux(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flux"))
        .current_dir(cwd)
        .args(args)
        .env("NO_COLOR", "1")
        .env("FLUX_HOME", cwd.join("flux-home"))
        .envs([NO_VERIFY_EACH])
        .output()
        .expect("run flux")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n")
}

/// Runs `flux`, which must succeed.
fn flux_ok(args: &[&str], cwd: &Path) -> Output {
    let output = flux(args, cwd);
    assert!(
        output.status.success(),
        "flux {args:?} failed:\n{}{}",
        stdout(&output),
        stderr(&output)
    );
    output
}

/// The modules a run compiled, from its progress lines.
fn compiled(output: &Output) -> Vec<String> {
    stderr(output)
        .lines()
        .filter_map(|line| line.split_once("] Compiling "))
        // `[lir→llvm] Compiling via ...` names no module.
        .filter(|(count, _)| count.contains(" of "))
        .map(|(_, module)| module.trim().to_string())
        .collect()
}

/// A package `app` whose `src/main.flx` is `main`, with `manifest` added to
/// its `flux.toml`.
fn app(scratch: &Scratch, manifest: &str, main: &str) {
    scratch.write(
        "flux.toml",
        &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n{manifest}"),
    );
    scratch.write("src/main.flx", main);
}

const HELLO: &str = "fn main() with IO { print(\"hello\") }\n";

/// A build compiled for its errors only, so the run after it started over.
#[test]
fn a_vm_build_leaves_a_cache_the_next_run_uses_ki373() {
    let scratch = Scratch::new("profile-vm-build");
    app(&scratch, "", HELLO);
    let built = flux_ok(&["build"], scratch.path());
    assert!(!stdout(&built).contains("hello"), "a build ran the program");
    assert!(!compiled(&built).is_empty(), "{}", stderr(&built));

    let run = flux_ok(&["run"], scratch.path());
    assert_eq!(stdout(&run), "\"hello\"\n");
    assert_eq!(compiled(&run), Vec::<String>::new(), "the run compiled again");
}

/// Each module had one interface file, which every build overwrote with its own
/// settings, so going back to a profile compiled everything again (KI-374).
#[test]
fn going_back_to_a_setting_compiles_nothing_ki374() {
    let scratch = Scratch::new("profile-switch");
    app(&scratch, "", HELLO);
    let plain = ["run", "--no-optimize"];
    let optimized = ["run", "--optimize"];
    flux_ok(&plain, scratch.path());
    flux_ok(&optimized, scratch.path());
    assert_eq!(compiled(&flux_ok(&plain, scratch.path())), Vec::<String>::new());
    assert_eq!(compiled(&flux_ok(&optimized, scratch.path())), Vec::<String>::new());
}

/// An edit is still seen under every setting, not only the one it was built
/// with.
#[test]
fn an_edit_reaches_every_setting_ki374() {
    let scratch = Scratch::new("profile-switch-edit");
    app(&scratch, "", "import App.Util as Util\n\nfn main() with IO { print(Util.tag()) }\n");
    let util = |tag: &str| {
        scratch.write(
            "src/App/Util.flx",
            &format!("module App.Util {{\n    public fn tag() -> String {{ \"{tag}\" }}\n}}\n"),
        );
    };
    let settings = [["run", "--no-optimize"], ["run", "--optimize"]];
    for tag in ["first", "second", "first"] {
        util(tag);
        for args in settings {
            assert_eq!(stdout(&flux_ok(&args, scratch.path())), format!("\"{tag}\"\n"), "{args:?}");
        }
    }
}

/// `--quiet` reached only the serial path, so a cached build still printed a
/// line per module and named its backend.
#[test]
fn a_quiet_command_prints_only_what_the_program_prints() {
    let scratch = Scratch::new("profile-quiet");
    app(&scratch, "", HELLO);
    for command in ["build", "check", "run", "run"] {
        let output = flux_ok(&[command, "--quiet"], scratch.path());
        assert_eq!(stderr(&output), "", "flux {command} --quiet");
        assert_eq!(stdout(&output), if command == "run" { "\"hello\"\n" } else { "" });
    }
}

/// Scripts, snapshots and editors read this output, so the live line and the
/// closing lines are for a terminal only.
#[test]
fn piped_output_has_the_module_lines_and_nothing_live() {
    let scratch = Scratch::new("profile-piped");
    app(&scratch, "", HELLO);
    let first = stderr(&flux_ok(&["run"], scratch.path()));
    let last = first.lines().rev().take(2).collect::<Vec<_>>();
    assert_eq!(
        last,
        ["[cfg→vm] Running via CFG → bytecode VM backend...", "[18 of 18] Compiling  main"]
    );
    let again = stderr(&flux_ok(&["run"], scratch.path()));
    assert!(again.contains("[18 of 18] Cached     main\n"), "{again}");
    for text in [&first, &again] {
        assert!(!text.contains('\r') && !text.contains("Finished"), "{text}");
    }
}

const TRACED: &str = "[profile.traced]\ninherits = \"dev\"\ndebug = true\n";

/// The `targets` that `flux metadata` reports with `args`.
fn targets(scratch: &Scratch, args: &[&str]) -> serde_json::Value {
    let args = [&["metadata", "--format", "json"], args].concat();
    let output = flux_ok(&args, scratch.path());
    let value: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("metadata json");
    value["targets"].clone()
}

#[test]
fn a_flag_overrides_the_profile_debug_setting() {
    let scratch = Scratch::new("profile-debug-flag");
    app(&scratch, TRACED, HELLO);
    assert_eq!(targets(&scratch, &[])["debug"], false);
    assert_eq!(targets(&scratch, &["-g"])["debug"], true);
    assert_eq!(targets(&scratch, &["--profile", "traced"])["debug"], true);
    assert_eq!(targets(&scratch, &["--profile", "traced", "--no-debug"])["debug"], false);
}

#[test]
fn a_flag_overrides_the_profile_lto_setting() {
    let scratch = Scratch::new("profile-lto-flag");
    app(&scratch, "[profile.release]\nlto = true\n", HELLO);
    assert_eq!(targets(&scratch, &[])["lto"], false);
    assert_eq!(targets(&scratch, &["--lto"])["lto"], true);
    assert_eq!(targets(&scratch, &["--profile", "release"])["lto"], true);
    assert_eq!(targets(&scratch, &["--profile", "release", "--no-lto"])["lto"], false);
}

/// `debug = true` is `-g`: a run with one reuses what the other compiled.
#[test]
fn a_debug_profile_builds_what_the_flag_builds() {
    let scratch = Scratch::new("profile-debug-same");
    app(&scratch, TRACED, HELLO);
    assert!(!compiled(&flux_ok(&["run", "-g"], scratch.path())).is_empty());
    let traced = flux_ok(&["run", "--profile", "traced"], scratch.path());
    assert_eq!(compiled(&traced), Vec::<String>::new());
}

#[cfg(feature = "llvm")]
mod native {
    use super::*;

    fn program(scratch: &Scratch, profile: &str, name: &str) -> std::path::PathBuf {
        scratch
            .path()
            .join("target/bin")
            .join(profile)
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }

    /// `flux build` stopped after the errors, with nothing to run (KI-373).
    #[test]
    fn a_native_build_writes_an_executable_ki373() {
        let scratch = Scratch::new("profile-native-build");
        app(&scratch, "", HELLO);
        let built = flux_ok(&["build", "--profile", "release"], scratch.path());
        assert!(!stdout(&built).contains("hello"), "a build ran the program");

        let program = program(&scratch, "release", "app");
        let ran = Command::new(&program).output().expect("run the built program");
        assert_eq!(stdout(&ran), "\"hello\"\n");
    }

    /// Flume resolves the package on the VM before each command, in the same
    /// cache, so a release run compiled and linked everything every time
    /// (KI-374).
    #[test]
    fn a_native_run_after_a_build_compiles_and_links_nothing_ki374() {
        let scratch = Scratch::new("profile-native-warm");
        app(&scratch, "", HELLO);
        flux_ok(&["build", "--profile", "release"], scratch.path());
        flux_ok(&["run"], scratch.path());
        let run = flux_ok(&["run", "--profile", "release", "--verbose"], scratch.path());
        assert_eq!(stdout(&run), "\"hello\"\n");
        assert_eq!(compiled(&run), Vec::<String>::new());
        assert!(stderr(&run).contains("binary up-to-date"), "{}", stderr(&run));
    }

    #[test]
    fn a_quiet_native_command_prints_only_what_the_program_prints() {
        let scratch = Scratch::new("profile-native-quiet");
        app(&scratch, "", HELLO);
        for command in ["build", "run", "run"] {
            let args = [command, "--quiet", "--profile", "release"];
            let output = flux_ok(&args, scratch.path());
            assert_eq!(stderr(&output), "", "flux {command} --quiet");
            assert_eq!(stdout(&output), if command == "run" { "\"hello\"\n" } else { "" });
        }
    }

    /// A profile changes how fast a program runs and not what it does, so a
    /// package's tests give the same results under each one.
    #[test]
    fn a_package_passes_and_fails_the_same_tests_under_dev_and_release() {
        let scratch = Scratch::new("profile-native-tests");
        let source = "import Flow.Array as Array\n\n\
                      fn main() with IO { print(0) }\n\n\
                      fn third(xs: Array<Int>) -> Int { Array.get_or(xs, 2, 0) }\n\n\
                      fn test_floats() with IO { assert_eq(0.1 + 0.2 == 0.3, false) }\n\
                      fn test_division() with IO { assert_eq(-7 / 2, -3) }\n\
                      fn test_wrong_answer() with IO { assert_eq(third([|1, 2, 3|]), 4) }\n\
                      fn test_out_of_bounds() with IO {\n    \
                          print(Array.update([|1, 2, 3|], 5, 9))\n}\n";
        app(&scratch, "", source);
        let results = |profile: &str| {
            let output = flux(&["test", "--profile", profile], scratch.path());
            let text = stdout(&output) + &stderr(&output);
            let mut tests = Vec::new();
            for line in text.lines() {
                let words = line.split_whitespace().collect::<Vec<_>>();
                if let [verdict @ ("PASS" | "FAIL"), name, ..] = words[..] {
                    tests.push(format!("{verdict} {name}"));
                }
            }
            (output.status.code(), tests)
        };
        let dev = results("dev");
        assert_eq!(
            dev,
            (
                Some(1),
                [
                    "PASS test_floats",
                    "PASS test_division",
                    "FAIL test_wrong_answer",
                    "FAIL test_out_of_bounds"
                ]
                .map(String::from)
                .to_vec()
            )
        );
        assert_eq!(results("release"), dev);
    }

    /// Link-time optimization inlines the runtime and other modules into the
    /// program, and an error must still name the line it came from (KI-283).
    #[cfg(target_os = "macos")]
    #[test]
    fn link_time_optimization_keeps_the_place_of_an_error_ki283() {
        let scratch = Scratch::new("profile-native-lto-error");
        let source = "import Flow.Map as Map\n\n\
                      fn pair(a: Int) -> (Int, Int) { (a, a) }\n\n\
                      fn main() with IO {\n    print(Map.set({}, pair(1), \"a\"))\n}\n";
        app(&scratch, "", source);
        let error = |args: &[&str]| {
            let args = [&["run", "--quiet", "--profile", "release"], args].concat();
            let output = flux(&args, scratch.path());
            assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
            stderr(&output)
        };
        let plain = error(&[]);
        assert!(plain.contains("src/main.flx:6:11"), "{plain}");
        assert_eq!(error(&["--lto"]), plain);
        assert_eq!(error(&["--lto", "--no-cache"]), plain);
    }

    /// Both builds write `target/bin/release/app`, so going back must link
    /// again and not run the other's program.
    #[cfg(target_os = "macos")]
    #[test]
    fn turning_link_time_optimization_off_links_again() {
        let scratch = Scratch::new("profile-native-lto-off");
        app(&scratch, "", HELLO);
        let release = ["build", "--profile", "release"];
        let bytes = || std::fs::read(program(&scratch, "release", "app")).expect("a program");
        flux_ok(&release, scratch.path());
        let plain = bytes();
        flux_ok(&[&release[..], &["--lto"]].concat(), scratch.path());
        let lto = bytes();
        assert!(lto != plain, "--lto linked the same program");
        flux_ok(&release, scratch.path());
        assert!(bytes() != lto, "the program linked with --lto was kept");
    }

    #[test]
    fn a_custom_profile_has_its_own_program() {
        let scratch = Scratch::new("profile-native-custom");
        app(&scratch, "[profile.dev-native]\ninherits = \"dev\"\nbackend = \"native\"\n", HELLO);
        flux_ok(&["build", "--profile", "dev-native"], scratch.path());
        assert!(program(&scratch, "dev-native", "app").is_file());
        let targets = targets(&scratch, &["--profile", "dev-native"]);
        assert_eq!(targets["backend"], "native");
        assert_eq!(targets["optimize"], false);
    }

    /// A program copied to another machine has no cache beside it (KI-380).
    #[test]
    fn a_built_program_names_the_line_of_an_error_without_the_cache_ki380() {
        let scratch = Scratch::new("profile-native-moved");
        app(&scratch, "", "fn main() with IO {\n    print(1)\n    panic(\"too big\")\n}\n");
        flux_ok(&["build", "--profile", "release"], scratch.path());
        for cache in ["target/flux", "flux-home"] {
            std::fs::remove_dir_all(scratch.path().join(cache)).expect("remove the cache");
        }
        let ran = Command::new(program(&scratch, "release", "app")).output().expect("run app");
        assert_eq!(ran.status.code(), Some(1));
        assert!(stderr(&ran).contains("main.flx:3:5"), "{}", stderr(&ran));
    }

    #[cfg(target_os = "macos")]
    const TRACED_NATIVE: &str =
        "[profile.traced]\ninherits = \"dev\"\nbackend = \"native\"\ndebug = true\n";

    /// The id the linker gave `file`. A debugger reads a `.dSYM` only when
    /// its id is the program's.
    #[cfg(target_os = "macos")]
    fn uuid(file: &Path) -> String {
        let output =
            Command::new("dwarfdump").arg("--uuid").arg(file).output().expect("run dwarfdump");
        let text = stdout(&output);
        text.split_whitespace()
            .nth(1)
            .unwrap_or_else(|| panic!("no UUID in {}: {text}{}", file.display(), stderr(&output)))
            .to_string()
    }

    /// Without a `.dSYM` a debugger needs the objects in the cache, which the
    /// user may remove.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_debug_build_leaves_its_debug_information_beside_the_program() {
        let scratch = Scratch::new("profile-native-dsym");
        app(&scratch, TRACED_NATIVE, HELLO);
        flux_ok(&["build", "--profile", "traced"], scratch.path());
        let program = program(&scratch, "traced", "app");
        assert_eq!(uuid(&program.with_extension("dSYM")), uuid(&program));
    }

    /// A run links the same file and leaves the `.dSYM` to the next build,
    /// which then has nothing to link.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_debug_build_after_a_run_has_the_debug_information_of_that_program() {
        let scratch = Scratch::new("profile-native-dsym-run");
        app(&scratch, TRACED_NATIVE, HELLO);
        let program = program(&scratch, "traced", "app");
        let dsym = program.with_extension("dSYM");
        flux_ok(&["run", "--profile", "traced"], scratch.path());
        flux_ok(&["build", "--profile", "traced"], scratch.path());
        assert_eq!(uuid(&dsym), uuid(&program));

        scratch.write("src/main.flx", "fn main() with IO {\n    print(\"edited\")\n}\n");
        flux_ok(&["run", "--profile", "traced"], scratch.path());
        assert!(!dsym.exists(), "the .dSYM of the program before the edit was kept");
        flux_ok(&["build", "--profile", "traced"], scratch.path());
        assert_eq!(uuid(&dsym), uuid(&program));
    }

    #[test]
    fn a_named_bin_and_an_output_path_name_the_executable_ki373() {
        let scratch = Scratch::new("profile-native-bin");
        app(&scratch, "[[bin]]\nname = \"tool\"\npath = \"src/bin/tool.flx\"\n", HELLO);
        scratch.write("src/bin/tool.flx", "fn main() with IO { print(\"tool\") }\n");

        flux_ok(&["build", "--profile", "release", "--bin", "tool"], scratch.path());
        let ran = Command::new(program(&scratch, "release", "tool")).output().expect("run tool");
        assert_eq!(stdout(&ran), "\"tool\"\n");

        let out = scratch.join(&format!("chosen{}", std::env::consts::EXE_SUFFIX));
        let out_arg = out.to_str().expect("a UTF-8 path");
        flux_ok(&["build", "--profile", "release", "-o", out_arg], scratch.path());
        let ran = Command::new(&out).output().expect("run the chosen path");
        assert_eq!(stdout(&ran), "\"hello\"\n");
    }

    /// A library has no `main` to link, and still compiles (KI-110).
    #[test]
    fn a_native_library_build_compiles_and_links_nothing_ki373() {
        let scratch = Scratch::new("profile-native-lib");
        scratch.write("flux.toml", "[package]\nname = \"shapes\"\nversion = \"0.1.0\"\n");
        scratch.write(
            "src/Shapes.flx",
            "import Flow.List as List\n\nmodule Shapes {\n    \
             public fn total(xs: List<Int>) -> Int { List.sum(xs) }\n}\n",
        );
        flux_ok(&["build", "--profile", "release"], scratch.path());
        assert!(!scratch.path().join("target/bin").exists(), "a library got an executable");
    }

    /// `check` answers one question and writes no program.
    #[test]
    fn a_native_check_writes_no_executable() {
        let scratch = Scratch::new("profile-native-check");
        app(&scratch, "", HELLO);
        flux_ok(&["check", "--profile", "release"], scratch.path());
        assert!(!scratch.path().join("target/bin").exists());
    }
}
