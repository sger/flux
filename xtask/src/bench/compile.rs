//! `cargo xtask bench compile`: times compiling the benchmark programs,
//! `flux <program> --dump-cfg -O --no-cache`, plain and with
//! `--verify-each`, in one hyperfine run, so both modes see the same machine.
//! Proposal 0213 judges what typed Core costs the compiler by these numbers:
//! carrying types costs the plain compile, and the typed lint the
//! verify-each one.
//!
//! `--no-cache` compiles the standard library on every run as well, so each
//! figure includes it. Results are compared with
//! `benchmarks/baselines/<os>-<arch>/compile.json`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use super::table::{self, Benchmark};
use super::{BENCH_DIR, Case, hyperfine, report};

/// The suffix of a case's name that compiles plain.
pub const PLAIN: &str = "/compile";
/// The suffix of a case's name that compiles with `--verify-each`.
pub const VERIFY_EACH: &str = "/compile-verify-each";

pub struct Options {
    /// A benchmark's name, a group, or `all`.
    pub target: String,
    pub runs: Option<usize>,
    pub warmup: usize,
    pub save_baseline: bool,
    pub report_file: Option<PathBuf>,
    pub build: bool,
}

pub fn run(root: &Path, options: &Options) -> Result<bool, String> {
    let benchmarks = table::select(&options.target)?;
    let hyperfine = super::hyperfine_path()?;
    if options.build {
        super::build_rust(root, &[], &["--release", "--features", "llvm"])?;
    }
    super::prepare_bench_dir(root)?;

    let cases = cases(&benchmarks);
    let name = results_name(&options.target);
    let results_file = format!("{BENCH_DIR}/{name}.json");
    let mut cmd = command(root, &hyperfine, &cases, options, &results_file);
    super::run_hyperfine(&mut cmd)?;

    let results = hyperfine::parse(&super::read(&root.join(&results_file))?)?;
    let platform = super::platform();
    let baseline_file = format!("benchmarks/baselines/{platform}/{name}.json");
    let baseline = match fs::read_to_string(root.join(&baseline_file)) {
        Ok(text) => Some(hyperfine::parse(&text)?),
        Err(_) => None,
    };
    let text = report::render_compile(&report::CompileReport {
        generated: report::utc_timestamp(
            SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
        ),
        platform: &platform,
        runs: options.runs.map_or("3 to 50, as hyperfine chose".to_string(), |n| n.to_string()),
        warmup: options.warmup,
        cases: &results,
        baseline: baseline.as_deref().map(|cases| (baseline_file.clone(), cases)),
    });
    println!("\n{text}");

    let report_file = options
        .report_file
        .clone()
        .unwrap_or_else(|| root.join(BENCH_DIR).join(format!("{name}.md")));
    fs::write(&report_file, &text).map_err(|e| format!("{}: {e}", report_file.display()))?;
    println!("Wrote report: {}", report_file.display());

    if options.save_baseline {
        let baseline_path = root.join(&baseline_file);
        if let Some(dir) = baseline_path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        fs::copy(root.join(&results_file), &baseline_path)
            .map_err(|e| format!("{baseline_file}: {e}"))?;
        println!("Saved baseline: {baseline_file}");
    }
    Ok(true)
}

/// Two cases per program, the plain compile and then the one with
/// `--verify-each`, named by the program's file stem.
fn cases(benchmarks: &[&Benchmark]) -> Vec<Case> {
    let mut cases = Vec::new();
    for program in benchmarks.iter().flat_map(|b| b.flux_programs()) {
        let stem = Path::new(&program)
            .file_stem()
            .map_or_else(|| program.clone(), |stem| stem.to_string_lossy().into_owned());
        let plain: Vec<String> = vec![
            super::exe("./target/release/flux"),
            program,
            "--dump-cfg".into(),
            "-O".into(),
            "--no-cache".into(),
        ];
        let mut verify_each = plain.clone();
        verify_each.push("--verify-each".into());
        cases.push(Case { name: format!("{stem}{PLAIN}"), argv: plain });
        cases.push(Case { name: format!("{stem}{VERIFY_EACH}"), argv: verify_each });
    }
    cases
}

/// The results, report and baseline file name: `compile` for every
/// program, `compile_<target>` for a part, so a trial on one program never
/// replaces the whole baseline.
fn results_name(target: &str) -> String {
    if target == "all" { "compile".to_string() } else { format!("compile_{target}") }
}

fn command(
    root: &Path,
    hyperfine: &Path,
    cases: &[Case],
    options: &Options,
    results_file: &str,
) -> Command {
    let mut cmd = super::hyperfine_command(
        root,
        hyperfine,
        cases,
        options.runs,
        options.warmup,
        results_file,
    );
    for name in ENV_REMOVED {
        cmd.env_remove(name);
    }
    cmd
}

/// Variables the cases run without, so a result does not depend on the
/// shell it was started from.
/// - `FLUX_VERIFY_EACH=1` turns the checks on as the flag does, so the plain
///   cases would verify too.
/// - VS Code's terminal sets `MallocNanoZone=0`, which turns off macOS's
///   allocator for small blocks. On 2026-12-20 that added 9% to the
///   instructions of compiling `rec_fib`; without it every terminal measures
///   the system's default allocator.
const ENV_REMOVED: [&str; 2] = ["FLUX_VERIFY_EACH", "MallocNanoZone"];

#[cfg(test)]
mod tests {
    use super::*;

    fn options(target: &str) -> Options {
        Options {
            target: target.into(),
            runs: Some(3),
            warmup: 1,
            save_baseline: false,
            report_file: None,
            build: false,
        }
    }

    #[test]
    fn each_program_is_compiled_plain_and_with_verify_each() {
        let cases = cases(&table::select("tak").unwrap());
        let names: Vec<&str> = cases.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["tak/compile", "tak/compile-verify-each"]);
        let flux = super::super::exe("./target/release/flux");
        assert_eq!(
            cases[0].argv,
            [flux.as_str(), "benchmarks/flux/tak.flx", "--dump-cfg", "-O", "--no-cache"]
        );
        assert_eq!(cases[1].argv[..5], cases[0].argv[..]);
        assert_eq!(cases[1].argv[5], "--verify-each");
    }

    #[test]
    fn a_twin_is_compiled_too() {
        let twin = table::BENCHMARKS.iter().find(|b| b.twin).unwrap();
        let names: Vec<String> = cases(&[twin]).into_iter().map(|c| c.name).collect();
        assert_eq!(
            names,
            [
                format!("{}{PLAIN}", twin.name),
                format!("{}{VERIFY_EACH}", twin.name),
                format!("{}_direct{PLAIN}", twin.name),
                format!("{}_direct{VERIFY_EACH}", twin.name),
            ]
        );
    }

    #[test]
    fn the_cases_do_not_inherit_variables_that_change_the_result() {
        let cmd = command(Path::new("."), Path::new("hyperfine"), &[], &options("tak"), "x.json");
        for name in ["FLUX_VERIFY_EACH", "MallocNanoZone"] {
            assert!(
                cmd.get_envs().any(|(key, value)| key == name && value.is_none()),
                "{name} is not removed"
            );
        }
    }

    #[test]
    fn only_a_run_of_every_program_uses_the_whole_baseline() {
        assert_eq!(results_name("all"), "compile");
        assert_eq!(results_name("tak"), "compile_tak");
        assert_eq!(results_name("effects"), "compile_effects");
    }
}
