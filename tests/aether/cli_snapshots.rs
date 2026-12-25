use crate::support::scratch;

use flux::parity::normalize;
use scratch::Scratch;
use scratch::workspace_root;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

// Native backend CLI runs share cache and output paths for the same fixture, so serialize command
// execution ONLY when the invocation uses `--native` (which writes .o / .ll / binary artifacts
// into a shared directory). Dump-only invocations (`--dump-core`, `--dump-aether`, …) are
// read-only from the runtime's perspective and can run in parallel under cargo's default
// thread pool.
static CLI_LOCK: Mutex<()> = Mutex::new(());

fn program_path(rel: &str) -> PathBuf {
    workspace_root().join(rel)
}

fn needs_cli_lock(args: &[&str]) -> bool {
    args.iter().any(|a| *a == "--native" || *a == "--emit-binary")
}

fn run_flux_output(args: &[&str]) -> std::process::Output {
    // Acquire the serialization lock only for commands that share on-disk artifact paths.
    let _lock = if needs_cli_lock(args) {
        Some(CLI_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    } else {
        None
    };
    let scratch = Scratch::new("aether-cli");
    Command::new(env!("CARGO_BIN_EXE_flux"))
        .current_dir(workspace_root())
        .args(scratch.cache_args())
        .args(args)
        .env("NO_COLOR", "1")
        .output()
        .unwrap_or_else(|e| panic!("failed to run flux with args {:?}: {e}", args))
}

fn run_flux(args: &[&str]) -> String {
    let output = run_flux_output(args);
    let mut text = String::new();
    text.push_str(&String::from_utf8_lossy(&output.stdout));
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    normalize_transcript(&text.replace("\r\n", "\n"))
}

fn run_flux_trace(args: &[&str]) -> (String, String) {
    let output = run_flux_output(args);
    assert!(
        output.status.success(),
        "expected flux {:?} to succeed, status={:?}\nstdout:\n{}\nstderr:\n{}",
        args,
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout =
        normalize_transcript(&String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"));
    let stderr =
        normalize_transcript(&String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"));
    (stdout, stderr)
}

fn run_flux_trace_snapshot(args: &[&str]) -> String {
    let _lock = if needs_cli_lock(args) {
        Some(CLI_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    } else {
        None
    };
    let scratch = Scratch::new("aether-cli");
    let output = Command::new(env!("CARGO_BIN_EXE_flux"))
        .current_dir(workspace_root())
        .args(scratch.cache_args())
        .args(args)
        .env("NO_COLOR", "1")
        // The trace reports whether the cache is on.
        .envs([scratch::NO_VERIFY_EACH])
        .output()
        .unwrap_or_else(|e| panic!("failed to run flux with args {:?}: {e}", args));

    let mut text = String::new();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text.push_str(&String::from_utf8_lossy(&output.stdout));
    normalize_transcript(&text.replace("\r\n", "\n"))
}

fn normalize_transcript(text: &str) -> String {
    let ws = workspace_root().to_string_lossy().to_string();
    let ws_forward = ws.replace('\\', "/");
    let mut normalized = Vec::new();
    let mut pending_drops = Vec::new();

    for line in text.lines() {
        // Replace absolute workspace path with a stable placeholder so
        // snapshots don't break across machines (local vs CI).
        let mut line = line
            .replace(&ws, "<workspace>")
            .replace(&ws_forward, "<workspace>")
            .replace("<workspace>\\", "<workspace>/");
        if line.contains("<workspace>") {
            line = line.replace('\\', "/");
        }

        if is_plain_drop_line(&line) {
            pending_drops.push(line);
            continue;
        }

        flush_sorted_drops(&mut normalized, &mut pending_drops);
        normalized.push(line);
    }

    flush_sorted_drops(&mut normalized, &mut pending_drops);
    normalized.join("\n")
}

fn flush_sorted_drops(normalized: &mut Vec<String>, pending_drops: &mut Vec<String>) {
    pending_drops.sort();
    normalized.append(pending_drops);
}

fn is_plain_drop_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("drop ") && !trimmed.contains('(')
}

fn snapshot_name(rel: &str, mode: &str) -> String {
    // Named after the program within its corpus, `aether/bench_reuse`.
    let rel = rel.trim_start_matches("examples/").trim_start_matches("tests/programs/");
    format!("aether__{}__{}", rel.strip_suffix(".flx").unwrap_or(rel).replace('/', "__"), mode)
}

/// Extract one top-level definition from a `--dump-core=debug` transcript.
///
/// The full dump is ~2900 lines and nearly all of it is standard library, so
/// pinning it whole would bury the signal and repaint the snapshot on every
/// unrelated `lib/Flow` change. What this gate is watching is whether a binder
/// still has a concrete type, and so its representation, so it snapshots the
/// one definition that shows them.
fn extract_core_def(transcript: &str, def_name: &str) -> String {
    let head = format!("letrec {def_name} ");
    let mut out = Vec::new();
    let mut inside = false;
    for line in transcript.lines() {
        let starts_def = line.starts_with("letrec ") || line.starts_with("def ");
        if inside && starts_def {
            break;
        }
        if !inside && line.starts_with(&head) {
            inside = true;
        }
        if inside {
            out.push(line.trim_end());
        }
    }
    assert!(
        !out.is_empty(),
        "no `{head}...` definition in the Core dump; it was renamed, inlined away, or the dump format changed"
    );
    // Binder ids (`#1302`) and temporaries (`%t523`) are counters over the
    // whole program, standard library included, so any unrelated change
    // renumbers them and this gate would cry wolf. Both are replaced with `N`.
    // The types that follow them, `: Int` or `: a`, are what this is watching,
    // and they survive the normalization.
    let mut normalized = String::new();
    let joined = out.join("\n");
    let mut chars = joined.chars().peekable();
    while let Some(c) = chars.next() {
        normalized.push(c);
        if c == '%' && chars.peek() == Some(&'t') {
            chars.next();
            normalized.push('t');
        } else if c != '#' {
            continue;
        }
        let mut saw_digit = false;
        while chars.peek().is_some_and(char::is_ascii_digit) {
            chars.next();
            saw_digit = true;
        }
        if saw_digit {
            normalized.push('N');
        }
    }
    normalized.push('\n');
    normalized
}

/// Pin one Core definition, to gate *specialisation quality* rather than
/// behaviour.
///
/// A despecialised program compiles, runs and returns the right answer, so no
/// test, parity sweep or compile snapshot in this repo can see it
/// (KI-098). This is the only gate that can. All of
/// 0.0.8's B-track is about specialisation, so the baseline has to exist
/// *before* that work lands, or there is nothing to measure it against.
fn assert_core_def_snapshot(rel: &str, def_name: &str, mode: &str) {
    let file = program_path(rel);
    let transcript = run_flux(&["--dump-core=debug", file.to_str().unwrap()]);
    let extracted = extract_core_def(&transcript, def_name);
    insta::with_settings!({
        snapshot_path => "../snapshots/aether",
        prepend_module_to_snapshot => false,
        omit_expression => true,
    }, {
        insta::assert_snapshot!(snapshot_name(rel, mode), extracted);
    });
}

fn assert_cli_snapshot(rel: &str, args: &[&str], mode: &str) {
    let file = program_path(rel);
    let mut cmd = args.to_vec();
    cmd.push(file.to_str().unwrap());
    let transcript = run_flux(&cmd);
    insta::with_settings!({
        snapshot_path => "../snapshots/aether",
        prepend_module_to_snapshot => false,
        omit_expression => true,
    }, {
        insta::assert_snapshot!(snapshot_name(rel, mode), transcript);
    });
}

fn assert_cli_snapshot_named(rel: &str, snapshot_rel: &str, args: &[&str], mode: &str) {
    let file = program_path(rel);
    let mut cmd = args.to_vec();
    cmd.push(file.to_str().unwrap());
    let transcript = run_flux(&cmd);
    insta::with_settings!({
        snapshot_path => "../snapshots/aether",
        prepend_module_to_snapshot => false,
        omit_expression => true,
    }, {
        insta::assert_snapshot!(snapshot_name(snapshot_rel, mode), transcript);
    });
}

fn assert_trace_snapshot(rel: &str, args: &[&str], mode: &str) {
    let file = program_path(rel);
    let mut cmd = args.to_vec();
    cmd.push(file.to_str().unwrap());
    let transcript = run_flux_trace_snapshot(&cmd);
    insta::with_settings!({
        snapshot_path => "../snapshots/aether",
        prepend_module_to_snapshot => false,
        omit_expression => true,
    }, {
        insta::assert_snapshot!(snapshot_name(rel, mode), transcript);
    });
}

#[cfg(feature = "llvm")]
fn assert_trace_snapshot_file_first(rel: &str, args: &[&str], mode: &str) {
    let file = program_path(rel);
    let mut cmd = vec![file.to_str().unwrap()];
    cmd.extend_from_slice(args);
    let transcript = run_flux_trace_snapshot(&cmd);
    insta::with_settings!({
        snapshot_path => "../snapshots/aether",
        prepend_module_to_snapshot => false,
        omit_expression => true,
    }, {
        insta::assert_snapshot!(snapshot_name(rel, mode), transcript);
    });
}

#[test]
fn snapshot_verify_aether_dump_core() {
    assert_cli_snapshot("tests/programs/aether/verify_aether.flx", &["--dump-core"], "dump_core");
}

#[test]
fn snapshot_verify_aether_dump_core_debug() {
    assert_cli_snapshot(
        "tests/programs/aether/verify_aether.flx",
        &["--dump-core=debug"],
        "dump_core_debug",
    );
}

#[test]
fn snapshot_verify_aether_dump_aether() {
    assert_cli_snapshot(
        "tests/programs/aether/verify_aether.flx",
        &["--dump-aether"],
        "dump_aether",
    );
}

#[test]
fn snapshot_bench_reuse_dump_aether() {
    assert_cli_snapshot("tests/programs/aether/bench_reuse.flx", &["--dump-aether"], "dump_aether");
}

/// The counts line of `name`'s section in an Aether dump, or `None` when the
/// dump leaves the function out because Aether added nothing to it.
fn aether_counts(dump: &str, name: &str) -> Option<String> {
    let heading = format!("── fn {name} ");
    let mut lines = dump.lines().skip_while(|line| !line.starts_with(&heading));
    lines.next()?;
    Some(lines.next().unwrap_or_default().trim().to_string())
}

#[test]
fn raw_int_and_bool_values_are_not_reference_counted() {
    let file = program_path("tests/programs/aether/scalar_rc.flx");
    let dump = run_flux(&["--dump-aether", file.to_str().unwrap()]);
    // Arithmetic, comparisons and call results stay raw or Bool: nothing to
    // copy or release.
    for name in ["count_true", "keys_above"] {
        if let Some(counts) = aether_counts(&dump, name) {
            assert!(counts.starts_with("Dups: 0  Drops: 0 "), "{name}: {counts}\n{dump}");
        }
    }
    // The Int field goes into a tuple as the uniform word it is in the
    // tree, so it is copied out of the borrowed tree; the Bool is not.
    let counts = aether_counts(&dump, "root_entry").unwrap_or_default();
    assert!(counts.starts_with("Dups: 1  Drops: 0 "), "root_entry: {counts}\n{dump}");
    // `build` releases its nested `build_go` closure. `build_go` reads its
    // Int parameters raw, so their unboxes consume them and each call gets
    // fresh boxes: nothing counts them.
    let counts = aether_counts(&dump, "build").unwrap_or_default();
    assert!(counts.starts_with("Dups: 0  Drops: 1 "), "build: {counts}\n{dump}");
}

#[test]
fn an_int_call_result_with_a_computed_argument_is_not_counted_ki256() {
    let file = program_path("tests/programs/aether/scalar_rc.flx");
    let dump = run_flux(&["--dump-aether", file.to_str().unwrap()]);
    // `fib(n - 1) + fib(n - 2)`: each call's argument is computed first, and
    // its result is read raw by the add, so the unbox consumes it. With
    // nothing to count, the dump leaves `fib` out.
    if let Some(counts) = aether_counts(&dump, "fib") {
        assert!(counts.starts_with("Dups: 0  Drops: 0 "), "fib: {counts}\n{dump}");
    }
}

#[test]
fn snapshot_bench_reuse_enabled_dump_aether() {
    assert_cli_snapshot(
        "tests/programs/aether/bench_reuse_enabled.flx",
        &["--dump-aether"],
        "dump_aether",
    );
}

#[test]
fn snapshot_bench_reuse_blocked_dump_aether() {
    assert_cli_snapshot(
        "tests/programs/aether/bench_reuse_blocked.flx",
        &["--dump-aether"],
        "dump_aether",
    );
}

#[test]
fn snapshot_hof_recursive_suite_dump_aether() {
    assert_cli_snapshot(
        "tests/programs/aether/hof_recursive_suite.flx",
        &["--dump-aether"],
        "dump_aether",
    );
}

#[test]
fn snapshot_tree_updates_dump_core_debug() {
    assert_cli_snapshot(
        "tests/programs/aether/tree_updates.flx",
        &["--dump-core=debug"],
        "dump_core_debug",
    );
}

#[test]
fn snapshot_queue_workload_dump_core_debug() {
    assert_cli_snapshot(
        "tests/programs/aether/queue_workload.flx",
        &["--dump-core=debug"],
        "dump_core_debug",
    );
}

#[test]
fn snapshot_forwarded_wrapper_reuse_dump_aether() {
    assert_cli_snapshot(
        "tests/programs/aether/forwarded_wrapper_reuse.flx",
        &["--dump-aether"],
        "dump_aether",
    );
}

#[test]
fn snapshot_opt_corpus_positive_dump_aether() {
    assert_cli_snapshot(
        "tests/programs/aether/opt_corpus_positive.flx",
        &["--dump-aether"],
        "dump_aether",
    );
}

#[test]
fn snapshot_opt_corpus_negative_dump_aether() {
    assert_cli_snapshot(
        "tests/programs/aether/opt_corpus_negative.flx",
        &["--dump-aether"],
        "dump_aether",
    );
}

#[test]
fn snapshot_fbip_success_cases_dump_aether() {
    assert_cli_snapshot(
        "tests/programs/aether/fbip_success_cases.flx",
        &["--dump-aether"],
        "dump_aether",
    );
}

#[test]
fn snapshot_fbip_failure_cases_dump_aether() {
    assert_cli_snapshot(
        "tests/programs/aether/fbip_failure_cases.flx",
        &["--dump-aether"],
        "dump_aether",
    );
}

#[test]
fn snapshot_borrow_calls_dump_core() {
    assert_cli_snapshot("tests/programs/aether/borrow_calls.flx", &["--dump-core"], "dump_core");
}

#[test]
fn snapshot_class_borrow_calls_dump_core() {
    assert_cli_snapshot(
        "tests/programs/aether/class_borrow_calls.flx",
        &["--dump-core"],
        "dump_core",
    );
}

#[test]
fn snapshot_polymorphic_core_types_dump_core_debug() {
    let file = program_path("tests/programs/aether/polymorphic_core_types.flx");
    let transcript = run_flux(&["--dump-core=debug", file.to_str().unwrap()]);
    let focused = transcript
        .lines()
        .filter(|line| {
            line.starts_with("letrec __tc_Eqish_Int_same :")
                || line.starts_with("letrec __tc_Eq_Int_eq : forall ")
                || line.starts_with("letrec id : forall a.")
                || line.starts_with("letrec choose : forall a.")
        })
        .collect::<Vec<_>>()
        .join("\n");
    insta::with_settings!({
        snapshot_path => "../snapshots/aether",
        prepend_module_to_snapshot => false,
        omit_expression => true,
    }, {
        insta::assert_snapshot!(
            "aether__aether__polymorphic_core_types__dump_core_debug",
            focused
        );
    });
}

#[test]
fn snapshot_class_borrow_calls_dump_aether() {
    assert_cli_snapshot(
        "tests/programs/aether/class_borrow_calls.flx",
        &["--dump-aether"],
        "dump_aether",
    );
}

#[test]
fn snapshot_reuse_specialization_dump_core_debug() {
    assert_cli_snapshot(
        "tests/programs/aether/reuse_specialization.flx",
        &["--dump-core=debug"],
        "dump_core_debug",
    );
}

#[test]
fn snapshot_drop_spec_branchy_dump_core_debug() {
    assert_cli_snapshot(
        "tests/programs/aether/drop_spec_branchy.flx",
        &["--dump-core=debug"],
        "dump_core_debug",
    );
}

#[test]
fn snapshot_drop_spec_recursive_dump_core_debug() {
    assert_cli_snapshot(
        "tests/programs/aether/drop_spec_recursive.flx",
        &["--dump-core=debug"],
        "dump_core_debug",
    );
}

#[test]
fn snapshot_fbip_failure_dump_aether() {
    assert_cli_snapshot_named(
        "tests/programs/compiler_errors/fbip_fail_nonfip_call.flx",
        "tests/programs/aether/fbip_fail_nonfip_call.flx",
        &["--dump-aether"],
        "dump_aether",
    );
}

#[test]
fn snapshot_verify_aether_trace_aether_vm() {
    assert_trace_snapshot(
        "tests/programs/aether/verify_aether.flx",
        &["--trace-aether"],
        "trace_aether_vm",
    );
}

#[cfg(feature = "llvm")]
#[test]
fn snapshot_verify_aether_trace_aether_native() {
    assert_trace_snapshot_file_first(
        "tests/programs/aether/verify_aether.flx",
        &["--native", "--trace-aether"],
        "trace_aether_llvm",
    );
}

#[test]
fn trace_aether_emits_report_on_stderr_and_program_output_on_stdout() {
    let file = program_path("tests/programs/aether/verify_aether.flx");
    let (stdout, stderr) = run_flux_trace(&["--trace-aether", file.to_str().unwrap()]);
    assert!(stderr.contains("── Aether Trace ──"), "stderr was:\n{stderr}");
    assert!(stderr.contains("Aether Ownership Report"), "stderr was:\n{stderr}");
    assert!(stderr.contains("backend: vm"), "stderr was:\n{stderr}");
    assert!(
        stderr.contains("pipeline: AST -> Core -> CFG -> bytecode -> VM"),
        "stderr was:\n{stderr}"
    );
    assert!(!stdout.trim().is_empty(), "stdout was empty");
    assert!(
        stdout.contains("[2, 4, 6]"),
        "stdout should contain the program output; stdout was:\n{stdout}"
    );
}

#[cfg(feature = "llvm")]
#[test]
fn native_trace_aether_emits_report_on_stderr_and_program_output_on_stdout() {
    let file = program_path("tests/programs/aether/verify_aether.flx");
    let (stdout, stderr) = run_flux_trace(&[file.to_str().unwrap(), "--native", "--trace-aether"]);
    assert!(stderr.contains("── Aether Trace ──"), "stderr was:\n{stderr}");
    assert!(stderr.contains("Aether Ownership Report"), "stderr was:\n{stderr}");
    assert!(stderr.contains("backend: native"), "stderr was:\n{stderr}");
    assert!(
        stderr.contains("pipeline: AST -> Core -> LIR -> LLVM -> native"),
        "stderr was:\n{stderr}"
    );
    assert!(!stdout.trim().is_empty(), "stdout was empty");
    assert!(
        stdout.contains("[2, 4, 6]"),
        "stdout should contain the program output; stdout was:\n{stdout}"
    );
}

#[test]
fn dump_aether_and_trace_aether_share_report_content() {
    let file = program_path("tests/programs/aether/verify_aether.flx");

    let dump = run_flux(&["--dump-aether", file.to_str().unwrap()]);
    let (_stdout, stderr) = run_flux_trace(&["--trace-aether", file.to_str().unwrap()]);
    let report = dump
        .split_once("Aether Ownership Report")
        .map(|(_, rest)| format!("Aether Ownership Report{rest}"))
        .unwrap_or(dump);
    let report_only = report.split("\nWarning:").next().unwrap_or(report.as_str()).trim_end();
    let shared_report = report_only
        .split_once("\n── fn my_map")
        .map(|(_, rest)| format!("── fn my_map{rest}"))
        .unwrap_or_else(|| report_only.to_string());
    let shared_report = shared_report
        .split("\n── Total ──")
        .next()
        .unwrap_or(shared_report.as_str())
        .trim_end()
        .to_string();
    let normalized_report = normalize::normalize_aether_dump(&shared_report);
    let normalized_stderr = normalize::normalize_aether_dump(&stderr);

    for needle in ["── fn my_map @fip ──", "── fn option_map @fip ──", "── fn main [handle×5] ──"]
    {
        assert!(
            normalized_report.contains(needle) && normalized_stderr.contains(needle),
            "trace stderr should include the fixture-local dump-aether sections\nmissing `{needle}`\n== report ==\n{shared_report}\n== stderr ==\n{stderr}"
        );
    }
}

#[cfg(feature = "llvm")]
#[test]
fn dump_aether_and_native_trace_aether_share_report_content() {
    let file = program_path("tests/programs/aether/verify_aether.flx");

    let dump = run_flux(&["--dump-aether", file.to_str().unwrap()]);
    let (_stdout, stderr) = run_flux_trace(&[file.to_str().unwrap(), "--native", "--trace-aether"]);
    let report = dump
        .split_once("Aether Ownership Report")
        .map(|(_, rest)| format!("Aether Ownership Report{rest}"))
        .unwrap_or(dump);
    let report_only = report.split("\nWarning:").next().unwrap_or(report.as_str()).trim_end();
    let shared_report = report_only
        .split_once("\n── fn my_map")
        .map(|(_, rest)| format!("── fn my_map{rest}"))
        .unwrap_or_else(|| report_only.to_string());
    let shared_report = shared_report
        .split("\n── Total ──")
        .next()
        .unwrap_or(shared_report.as_str())
        .trim_end()
        .to_string();
    let normalized_report = normalize::normalize_aether_dump(&shared_report);
    let normalized_stderr = normalize::normalize_aether_dump(&stderr);

    for needle in ["── fn my_map @fip ──", "── fn option_map @fip ──", "── fn main [handle×5] ──"]
    {
        assert!(
            normalized_report.contains(needle) && normalized_stderr.contains(needle),
            "native trace stderr should include the fixture-local dump-aether sections\nmissing `{needle}`\n== report ==\n{shared_report}\n== stderr ==\n{stderr}"
        );
    }
}

// ── KI-098: the specialisation gate ─────────────────────────────
//
// These two are a contrast pair, and the diff between their snapshots is the
// measurement. The programs are identical apart from one extra call site in
// the second, and both print the right answer — so nothing else in the test
// suite can tell them apart.
//
// `copy_head` is unannotated, so G5 generalizes it and its parameter type
// becomes a variable, which carries no `FluxRep`. B1 restores the
// representation where every call site agrees on one concrete instantiation.
// One call: `::(h#N: Int, t#N: List<Int>)`. Two calls: `::(h#N: a, t#N: List<a>)`.
//
// When B2 lands and specialises per instantiation, the despecialised snapshot
// should converge on the baseline's. That diff is what says the work paid off,
// and it cannot be reconstructed after the fact.

#[test]
fn snapshot_ki_098_baseline_core_def() {
    assert_core_def_snapshot(
        "tests/programs/generics/failing/degraded/ki_098_baseline_one_instantiation.flx",
        "copy_head",
        "dump_core_def",
    );
}

#[test]
fn snapshot_ki_098_despecialised_core_def() {
    assert_core_def_snapshot(
        "tests/programs/generics/failing/degraded/ki_098_despecialised_two_instantiations.flx",
        "copy_head",
        "dump_core_def",
    );
}
