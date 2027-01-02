use super::*;

// ---------------------------------------------------------------------------
// Syntax test fixtures
// ---------------------------------------------------------------------------

fn run_syntax_fixture(name: &str, expected_count: u32) {
    let file = fixture_path(name);
    let output = run_flux(&["--test", file.to_str().unwrap()]);
    let text = combined_output(&output);

    assert!(output.status.success(), "expected all tests to pass in {}, output:\n{}", name, text);

    let summary = format!("{} tests: {} passed, 0 failed", expected_count, expected_count);
    assert!(text.contains(&summary), "expected '{}' in {}, output:\n{}", summary, name, text);
}

#[test]
fn test_syntax_let_and_operators() {
    run_syntax_fixture("syntax_let_and_operators.flx", 24);
}

#[test]
fn test_syntax_functions_and_lambdas() {
    run_syntax_fixture("syntax_functions_and_lambdas.flx", 16);
}

#[test]
fn test_syntax_control_flow() {
    run_syntax_fixture("syntax_control_flow.flx", 17);
}

#[test]
fn test_syntax_collections() {
    run_syntax_fixture("syntax_collections.flx", 30);
}

#[test]
fn test_syntax_pattern_matching() {
    run_syntax_fixture("syntax_pattern_matching.flx", 13);
}

#[test]
fn test_syntax_pipes_and_hof() {
    run_syntax_fixture("syntax_pipes_and_hof.flx", 30);
}

#[test]
fn test_syntax_strings() {
    run_syntax_fixture("syntax_strings.flx", 23);
}

#[test]
fn test_syntax_adt() {
    run_syntax_fixture("syntax_adt.flx", 10);
}

#[test]
fn test_syntax_comprehensions() {
    run_syntax_fixture("syntax_comprehensions.flx", 11);
}

#[test]
fn dump_core_prints_core_ir_and_exits_before_execution() {
    let file = program_path("examples/guide/arithmetic.flx");
    let output = run_flux(&["--dump-core", file.to_str().unwrap()]);
    let text = combined_output(&output);

    assert!(output.status.success(), "expected dump-core success, output:\n{}", text);
    assert!(text.contains("def main ="), "expected readable Core dump header, output:\n{}", text);
    assert!(
        text.contains("handle Console") && text.contains("__primop_print"),
        "expected readable Core dump to include the default Console handler, output:\n{}",
        text
    );
    assert!(
        text.contains("%t1"),
        "expected normalized temp names in readable dump, output:\n{}",
        text
    );
    assert!(
        !text.contains("#200000"),
        "readable dump should not contain raw synthetic names, output:\n{}",
        text
    );
    assert!(
        !text.contains("print#?"),
        "readable dump should hide external markers, output:\n{}",
        text
    );
    assert!(!text.contains("\n3\n"), "dump-core should not execute the program, output:\n{}", text);
}

#[test]
fn dump_core_debug_preserves_raw_identity_details() {
    let file = program_path("examples/guide/arithmetic.flx");
    let output = run_flux(&["--dump-core=debug", file.to_str().unwrap()]);
    let text = combined_output(&output);

    assert!(output.status.success(), "expected dump-core debug success, output:\n{}", text);
    assert!(
        text.contains("letrec main"),
        "expected raw main thunk shape in debug dump, output:\n{}",
        text
    );
    assert!(
        text.contains("Print("),
        "expected Print() primop after promotion in debug dump, output:\n{}",
        text
    );
    assert!(
        text.contains("[synthetic]"),
        "expected synthetic binder annotation in debug dump, output:\n{}",
        text
    );
    assert!(
        !text.contains("def main ="),
        "debug dump should not normalize main thunk shape, output:\n{}",
        text
    );
    assert!(
        !text.contains("\n3\n"),
        "dump-core debug should not execute the program, output:\n{}",
        text
    );
}

#[test]
fn dump_cfg_prints_cfg_ir_and_exits_before_execution() {
    let file = program_path("examples/guide/arithmetic.flx");
    let output = run_flux(&["--dump-cfg", file.to_str().unwrap()]);
    let text = combined_output(&output);

    assert!(output.status.success(), "expected dump-cfg success, output:\n{}", text);
    assert!(
        text.contains("fn #") || text.contains("fn <anon>"),
        "expected CFG function header, output:\n{}",
        text
    );
    assert!(text.contains("Return"), "expected CFG terminator, output:\n{}", text);
    assert!(!text.contains("\n3\n"), "dump-cfg should not execute the program, output:\n{}", text);
}

#[test]
fn dump_core_debug_excludes_aether_stats() {
    let file = program_path("tests/programs/aether/verify_aether.flx");
    let output = run_flux(&["--dump-core=debug", file.to_str().unwrap()]);
    let text = combined_output(&output);

    assert!(output.status.success(), "expected dump-core debug success, output:\n{}", text);
    assert!(
        !text.contains("── Aether stats ──"),
        "dump-core debug should stay semantic-only, output:\n{}",
        text
    );
    assert!(
        !text.contains("DropSpecs: "),
        "dump-core debug should not include Aether stats, output:\n{}",
        text
    );
}

#[test]
fn dump_core_debug_shows_explicit_polymorphism_without_dynamic() {
    let file = program_path("tests/programs/aether/polymorphic_core_types.flx");
    let output = run_flux(&["--dump-core=debug", file.to_str().unwrap()]);
    let text = combined_output(&output);

    assert!(output.status.success(), "expected dump-core debug success, output:\n{}", text);
    assert!(
        text.contains("forall "),
        "expected dump-core debug to render explicit polymorphism, output:\n{}",
        text
    );
    assert!(
        text.contains("letrec id : forall a.") && text.contains("letrec choose : forall a."),
        "expected dump-core debug to preserve explicit quantified polymorphism for local defs, output:\n{}",
        text
    );
    assert!(
        !text.contains("Dynamic"),
        "dump-core debug should not regress to semantic Dynamic placeholders, output:\n{}",
        text
    );
}

#[cfg(feature = "llvm")]
#[test]
fn test_native_aether_queue_workload_matches_vm_totals() {
    if !cli_supports_flag("--native") {
        eprintln!("skipping native CLI test: binary does not advertise --native");
        return;
    }
    let file = program_path("tests/programs/aether/queue_workload.flx");
    let output = run_flux(&[file.to_str().unwrap(), "--native", "--no-cache"]);
    let text = combined_output(&output);

    assert!(
        output.status.success(),
        "expected native success for queue_workload example, output:\n{}",
        text
    );
    assert!(
        text.contains("\"rotated total = 3502500\""),
        "expected native rotated total to match VM, output:\n{}",
        text
    );
    assert!(
        text.contains("\"drained total = 2001000\""),
        "expected native drained total to match VM, output:\n{}",
        text
    );
}

#[test]
fn test_aether_bench_reuse_enabled_prints_head_value() {
    let file = program_path("tests/programs/aether/bench_reuse_enabled.flx");
    let output = run_flux(&["--no-cache", file.to_str().unwrap()]);
    let text = combined_output(&output);

    assert!(
        output.status.success(),
        "expected VM success for bench_reuse_enabled example, output:\n{}",
        text
    );
    assert!(
        text.contains("\"enabled: result head = Some(101)\""),
        "expected mapped head output on VM backend, output:\n{}",
        text
    );
}

#[cfg(feature = "llvm")]
#[test]
fn test_native_aether_bench_reuse_enabled_prints_head_value() {
    if !cli_supports_flag("--native") {
        eprintln!("skipping native CLI test: binary does not advertise --native");
        return;
    }
    let file = program_path("tests/programs/aether/bench_reuse_enabled.flx");
    let output = run_flux(&[file.to_str().unwrap(), "--native", "--no-cache"]);
    let text = combined_output(&output);

    assert!(
        output.status.success(),
        "expected native success for bench_reuse_enabled example, output:\n{}",
        text
    );
    assert!(
        text.contains("\"enabled: result head = Some(101)\""),
        "expected mapped head output on native backend, output:\n{}",
        text
    );
}

#[cfg(feature = "llvm")]
#[test]
fn test_native_large_list_fold_is_stack_safe() {
    if !cli_supports_flag("--native") {
        eprintln!("skipping native CLI test: binary does not advertise --native");
        return;
    }

    let (_files, file) = write_temp_flux_file(
        "native_large_list_fold",
        r#"
fn main() with IO {
    let xs = range(1, 100001)
    let total = fold(xs, 0, \(acc, x) -> acc + x)
    print(total)
}
"#,
    );

    let output = run_flux(&[file.to_str().unwrap(), "--native", "--no-cache"]);
    let text = combined_output(&output);

    assert!(
        output.status.success(),
        "expected native large list fold to succeed, output:\n{}",
        text
    );
    assert!(
        text.contains("5000050000"),
        "expected native large list fold result, output:\n{}",
        text
    );
}

/// Local functions that capture `limits` and call each other, run from a fold
/// over a list long enough to overflow the stack if a call isn't a loop.
#[cfg(feature = "llvm")]
#[test]
fn test_native_capturing_local_functions_fold_a_large_list() {
    if !cli_supports_flag("--native") {
        eprintln!("skipping native CLI test: binary does not advertise --native");
        return;
    }

    let (_files, file) = write_temp_flux_file(
        "native_capturing_local_functions",
        r#"
import Flow.Map as Map

fn main() with IO {
    let limits = (10, 99999)

    fn digits(n) { if n < 10 { 1 } else { 1 + digits(n / 10) } }

    fn power(exp) { if exp <= 0 { 1 } else { 10 * power(exp - 1) } }

    fn doubled(seed) { seed * power(digits(seed)) + seed }

    fn in_limits(id, bounds) {
        let (low, high) = bounds
        id >= low && id <= high
    }

    fn add(state, id) {
        let seen = state.1
        if !in_limits(id, limits) || Map.has(seen, id) {
            state
        } else {
            (state.0 + id, Map.set(seen, id, true))
        }
    }

    fn pass(times, state) {
        if times == 0 {
            state
        } else {
            let next = fold(range(1, 100000), state, \(acc, seed) -> do { add(acc, doubled(seed)) })
            pass(times - 1, next)
        }
    }

    let found = pass(2, (0, {}))
    print(found.0)
    print(len(Map.keys(found.1)))
}
"#,
    );

    let output = run_flux(&[file.to_str().unwrap(), "--native", "--no-cache"]);
    let text = combined_output(&output);

    assert!(output.status.success(), "expected native success, output:\n{text}");
    let printed: Vec<&str> = text.lines().map(str::trim).collect();
    assert!(
        printed.windows(2).any(|pair| pair == ["495900", "99"]),
        "expected the sum and the count, output:\n{text}"
    );
}

#[test]
fn test_aether_bench_reuse_blocked_prints_head_value() {
    let file = program_path("tests/programs/aether/bench_reuse_blocked.flx");
    let output = run_flux(&["--no-cache", file.to_str().unwrap()]);
    let text = combined_output(&output);

    assert!(
        output.status.success(),
        "expected VM success for bench_reuse_blocked example, output:\n{}",
        text
    );
    assert!(
        text.contains("\"blocked: result head = Some(101)\""),
        "expected mapped head output on VM backend, output:\n{}",
        text
    );
}

#[cfg(feature = "llvm")]
#[test]
fn test_native_aether_bench_reuse_blocked_prints_head_value() {
    if !cli_supports_flag("--native") {
        eprintln!("skipping native CLI test: binary does not advertise --native");
        return;
    }
    let file = program_path("tests/programs/aether/bench_reuse_blocked.flx");
    let output = run_flux(&[file.to_str().unwrap(), "--native", "--no-cache"]);
    let text = combined_output(&output);

    assert!(
        output.status.success(),
        "expected native success for bench_reuse_blocked example, output:\n{}",
        text
    );
    assert!(
        text.contains("\"blocked: result head = Some(101)\""),
        "expected mapped head output on native backend, output:\n{}",
        text
    );
}

#[cfg(feature = "llvm")]
#[test]
fn test_native_using_modules_program_links_without_user_adts() {
    if !cli_supports_flag("--native") {
        eprintln!("skipping native CLI test: binary does not advertise --native");
        return;
    }
    let file = program_path("examples/guide/using_modules.flx");
    let output = run_flux(&[file.to_str().unwrap(), "--native", "--no-cache"]);
    let text = combined_output(&output);

    assert!(
        output.status.success(),
        "expected native success for using_modules example, output:\n{}",
        text
    );
    assert!(
        !text.contains("undefined symbol: flux_user_ctor_name"),
        "expected runtime stub to satisfy ctor-name symbol, output:\n{}",
        text
    );
}

/// Proposal 0203: an entry that fails to parse is skipped, and the module it
/// imports is still type-checked, with or without `--all-errors`. The flag
/// lifts stage filtering inside a file; it doesn't make the skipped entry's
/// type errors appear.
#[test]
fn an_entry_parse_failure_skips_only_the_entry_with_or_without_all_errors() {
    let file = program_path("tests/programs/type_system/failing/210_stage_all_errors_flag.flx");

    for args in [&["--no-cache", "--strict"][..], &["--no-cache", "--all-errors"][..]] {
        let mut args = args.to_vec();
        args.push(file.to_str().unwrap());
        let output = run_flux(&args);
        let text = combined_output(&output);
        assert!(!output.status.success(), "expected {args:?} to fail, output:\n{text}");
        assert!(text.contains("error[E071]"), "{args:?}: no entry parse error, output:\n{text}");
        assert!(
            text.contains("error[E300]") && text.contains("Stage150Type.flx"),
            "{args:?}: the import was not type-checked, output:\n{text}"
        );
        assert_eq!(text.matches("error[").count(), 2, "{args:?}: output:\n{text}");
        assert!(
            !text.contains("Downstream Errors Suppressed"),
            "{args:?}: no type error was suppressed, output:\n{text}"
        );
    }
}

#[test]
fn test_mode_parse_errors_exit_early_even_with_all_errors() {
    let file = fixture_path("parse_error.flx");

    let normal = run_flux(&["--test", file.to_str().unwrap()]);
    let normal_text = combined_output(&normal);
    assert!(
        !normal.status.success(),
        "expected parse failure in test mode, output:\n{}",
        normal_text
    );
    assert!(
        normal_text.contains("error[E071]") || normal_text.contains("error[E076]"),
        "expected parse diagnostics in test mode, output:\n{}",
        normal_text
    );

    let all = run_flux(&["--test", "--all-errors", file.to_str().unwrap()]);
    let all_text = combined_output(&all);
    assert!(
        !all.status.success(),
        "expected parse failure in test mode with --all-errors, output:\n{}",
        all_text
    );
    assert!(
        all_text.contains("error[E071]") || all_text.contains("error[E076]"),
        "expected parse diagnostics in test mode with --all-errors, output:\n{}",
        all_text
    );
    assert!(
        !all_text.contains("Downstream Errors Suppressed"),
        "test mode exits immediately on parse errors, so stage-filter suppression notes should not appear:\n{}",
        all_text
    );
}

#[test]
fn all_errors_flag_reveals_effect_diagnostics_after_type_errors() {
    let file = program_path("tests/programs/compiler_errors/adversarial/stage_all_errors/Main.flx");

    let default_output = run_flux(&["--no-cache", "--strict", file.to_str().unwrap()]);
    let default_text = combined_output(&default_output);
    assert!(
        !default_output.status.success(),
        "expected adversarial compiler fixture to fail in strict mode, output:\n{}",
        default_text
    );
    assert!(
        default_text.contains("error[E300]: Annotation Type Mismatch"),
        "expected visible type diagnostic in strict mode, output:\n{}",
        default_text
    );
    assert!(
        default_text.contains("error[E418]: Strict Effect Annotation Required"),
        "expected effect diagnostic to remain visible in a different module, output:\n{}",
        default_text
    );
    assert!(
        !default_text.contains("Downstream Errors Suppressed"),
        "did not expect a cross-module suppression note in default mode, output:\n{}",
        default_text
    );

    let all_output = run_flux(&["--no-cache", "--strict", "--all-errors", file.to_str().unwrap()]);
    let all_text = combined_output(&all_output);
    assert!(
        !all_output.status.success(),
        "expected adversarial compiler fixture to fail with --all-errors, output:\n{}",
        all_text
    );
    assert!(
        all_text.contains("error[E300]: Annotation Type Mismatch"),
        "expected type diagnostic visible with --all-errors, output:\n{}",
        all_text
    );
    assert!(
        all_text.contains("error[E418]: Strict Effect Annotation Required"),
        "expected effect diagnostic visible with --all-errors, output:\n{}",
        all_text
    );
}
