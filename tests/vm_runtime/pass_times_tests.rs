//! `flux --pass-times`: how long each compiler pass took, printed before the
//! program starts, and written to the `--stats-json` file with every row.

use std::process::Command;

use serde_json::Value;

use crate::support::flux_runner::{
    Ran, flux_source,
    scratch::{NO_VERIFY_EACH, Scratch},
    workspace_root,
};

const PROGRAM: &str = "fn main() with IO {\n    print(6 * 7)\n}\n";

/// Runs `PROGRAM` with `--pass-times --stats-json`. Returns the run and the
/// `passes` object of the file.
fn timed(tag: &str, no_cache: bool) -> (Ran, Value) {
    let scratch = Scratch::new(tag);
    let file = scratch.join("stats.json");
    let file_arg = file.to_str().expect("a UTF-8 scratch path");
    let (key, value) = NO_VERIFY_EACH;
    let run =
        flux_source(PROGRAM, tag).args(&["--pass-times", "--stats-json", file_arg]).env(key, value);
    let ran = if no_cache { run.no_cache() } else { run }.run();
    assert!(ran.success, "flux failed:\n{}", ran.stderr);
    let text = std::fs::read_to_string(&file).expect("--stats-json wrote its file");
    let stats: Value = serde_json::from_str(&text).expect("the file is JSON");
    (ran, stats["passes"].clone())
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The row at `path` in `rows`, each name one level deeper than the last.
fn row<'a>(rows: &'a Value, path: &[&str]) -> &'a Value {
    let (name, rest) = path.split_first().expect("a path");
    let found = list(rows)
        .iter()
        .find(|row| row["pass"] == *name)
        .unwrap_or_else(|| panic!("no `{name}` in {rows:#}"));
    if rest.is_empty() { found } else { row(&found["passes"], rest) }
}

#[test]
fn every_kind_of_pass_is_timed_and_the_steps_add_up() {
    let (ran, passes) = timed("pass-times-all", true);
    assert_eq!(ran.stdout.trim(), "42");
    assert!(ran.stderr.contains("── Pass times ──"), "{}", ran.stderr);

    let compile = &list(&passes["stages"])[0];
    assert_eq!(compile["stage"], "compile");
    assert!(list(&compile["modules"]).len() > 1, "{compile:#}");
    for path in [
        &["type inference", "infer"][..],
        &["core passes", "inline_lets"],
        &["core passes", "lint"],
        &["aether passes", "fusion"],
        &["cfg passes", "local_cse"],
        &["bytecode codegen"],
    ] {
        assert!(row(&compile["passes"], path)["runs"].as_u64() >= Some(1), "{path:?}");
    }

    let total = passes["total_ms"].as_f64().expect("a total");
    let steps: f64 = list(&passes["steps"]).iter().filter_map(|step| step["ms"].as_f64()).sum();
    assert!((total - steps).abs() < 0.01, "steps take {steps} ms of {total}");
}

#[test]
fn a_cached_run_shows_what_loading_the_cache_took() {
    let (ran, passes) = timed("pass-times-cached", false);
    assert_eq!(ran.stdout.trim(), "42");
    let compile = &list(&passes["stages"])[0];
    assert!(row(&compile["passes"], &["load bytecode"])["runs"].as_u64() >= Some(1));
}

/// The second run of a program starts without parsing its modules, on a path
/// of its own.
#[test]
fn a_fully_cached_start_is_timed_too() {
    let scratch = Scratch::new("pass-times-second-run");
    let program = scratch.write("fixture.flx", PROGRAM);
    let file = scratch.join("stats.json");
    for _ in 0..2 {
        let output = Command::new(env!("CARGO_BIN_EXE_flux"))
            .current_dir(workspace_root())
            .arg(&program)
            .args(["--pass-times", "--stats-json"])
            .arg(&file)
            .args(scratch.cache_args())
            .envs([NO_VERIFY_EACH])
            .output()
            .expect("run flux");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }
    let text = std::fs::read_to_string(&file).expect("--stats-json wrote its file");
    let stats: Value = serde_json::from_str(&text).expect("the file is JSON");
    let passes = &stats["passes"];

    row(&passes["steps"], &["cached program", "module graph", "load interface header"]);
    assert!(list(&passes["steps"]).iter().all(|step| step["pass"] != "compile modules"));
    let compile = &list(&passes["stages"])[0];
    let modules = list(&compile["modules"]).len() as u64;
    assert!(modules > 1, "{compile:#}");
    assert_eq!(row(&compile["passes"], &["load bytecode"])["runs"].as_u64(), Some(modules));
}

#[test]
fn a_program_that_does_not_compile_still_gets_its_times() {
    let ran = flux_source("fn main() with IO {\n    print(1 + \"a\")\n}\n", "pass-times-error")
        .args(&["--pass-times"])
        .run();
    assert!(!ran.success);
    assert_eq!(ran.stderr.matches("── Pass times ──").count(), 1, "{}", ran.stderr);
    assert!(ran.stderr.contains("type inference"), "{}", ran.stderr);
}

#[test]
fn nothing_is_reported_without_the_flag() {
    let scratch = Scratch::new("pass-times-off");
    let file = scratch.join("stats.json");
    let ran = flux_source(PROGRAM, "pass-times-off")
        .args(&["--stats-json", file.to_str().expect("a UTF-8 scratch path")])
        .run();
    assert!(ran.success, "{}", ran.stderr);
    assert!(!ran.stderr.contains("Pass times"), "{}", ran.stderr);
    let text = std::fs::read_to_string(&file).expect("--stats-json wrote its file");
    assert!(!text.contains("\"passes\""), "{text}");
}
