//! Repository tasks, run with `cargo xtask <command>` (an alias in
//! `.cargo/config.toml`).
//!
//! ```text
//! cargo xtask verify <tag> [--base <tag> [--cmp | --cmp=structure] [--accept-metrics]]
//!                    [--only <checks> | --skip <checks>] [--skip-suite] [--skip-sweeps]
//!                    [--det-sample <n>] [--jobs <n>]
//!     lint, the suite, the five corpus sweeps (each with a rerun of n files,
//!     default 50, that must give the same dumps; compared with --base's, by
//!     status and by dump; --cmp fails on any changed dump, --cmp=structure
//!     only on one that is more than renumbered) and parity, whose vm and
//!     vm_opt runs keep their counts in metrics.tsv; with --base, a count
//!     worse than the base's fails, unless --accept-metrics (`metrics.rs`),
//!     and each fixture runs on the VM again with the base's kept compiler,
//!     whose stdout and exit kind must match (behaviour, 0190 §11), and
//!     heap parity fails only on a fixture the base's heap parity passed;
//!     --only runs just the checks it names and --skip all but those, from
//!     fmt, clippy, suite, sweeps, parity, metrics, behaviour,
//!     debug-build-parity, debug-parity and heap-parity (--skip-suite and --skip-sweeps are
//!     --skip suite and --skip sweeps); a run that skips a check says so
//!     in its summary, since a merge needs them all; --jobs sets how many
//!     files the sweeps and parity steps run at once (default: cores - 2;
//!     --jobs 1 checks parity fixtures one at a time); outputs in
//!     .verify/<tag>/ (git-ignored; `store.rs`)
//! cargo xtask gate <tag> [--base <tag>] [--cmp | --cmp=structure] [--examples <dir>]...
//!                  [--ways <w,…>] [--fuzz <seeds>] [--fuzz-with <parts>] [--bench <target>]
//!                  [--only <steps> | --skip <steps>] [--dry-run]
//!     a change's checks in one command, stopping at the first that fails:
//!     parity-check of its examples (.verify/<tag>/ unless --examples, on
//!     --ways, default vm,llvm,llvm_heap), cargo test-all, verify <tag>
//!     without its suite (--base and --cmp go to it), fuzz for each seed
//!     (default 1,2; --fuzz-with is fuzz's --with), then bench <target>
//!     --full --no-vm --no-readme (default all); the steps are parity, test,
//!     verify, fuzz and bench; the summary lists every step; --dry-run
//!     prints the commands and runs none (`gate.rs`)
//! cargo xtask sweep --out <dir> [--mode cfg|core|core-opt|aether|lir|cache] [--files <list>]
//!                   [--jobs <n>] [--timeout <seconds>] [--flux <path>] [--determinism]
//!                   [--shuffle] [--shuffle-seed <n>]
//!     compile every .flx file under examples/, tests/ and lib/; with
//!     --determinism, twice into <dir>_a and <dir>_b, which must agree;
//!     --shuffle (seed 1, or --shuffle-seed) compiles the second sweep under
//!     flux's --shuffle-seed, and only a change of program fails, not one of
//!     numbering (0190 §9);
//!     --mode cache --determinism runs each tests/parity program twice with
//!     an empty cache and compares the caches written
//! cargo xtask prune [--keep <n>] [--keep-tag <tag>]... [--yes]
//!     delete all but the newest n (default 5) verify runs, and never a
//!     --keep-tag one; only lists them without --yes
//! cargo xtask compare <base sweep dir> <head sweep dir> [--content]
//!     exits 1 when a file is newly rejected or newly internal, or with
//!     --content when a file's dump changed
//! cargo xtask census [--tag <tag>] [--base <tag>] [--jobs <n>] [--ways <w,…>]
//!                    [--allow network] [<dir>…]
//!     run every .flx file on each way, classify each result, tag features,
//!     join failures to known issues and write the support matrix; outputs
//!     in .verify/census_<tag>/
//! cargo xtask rewrite [--kind reorder|rename|let-wrap|all] [--seed <n>]
//!                     [--ways <w,…>] [--jobs <n>] [<dir|file>…]
//!     rewrite each fixture (default tests/parity and examples/guide) in
//!     ways that cannot change its output, and check the copies against the
//!     original's output with parity-check; outputs in .verify/rewrite_<seed>/
//! cargo xtask fuzz [--seed <n>] [--count <n>] [--ways <w,…>] [--jobs <n>]
//!                  [--gen-only] [--with classes,values,effects,async,modules,order,bigints]
//!                  [--reruns <n>]
//!     generate well-typed programs (default 50, from seed 1) and run the
//!     ones that compile through parity-check (default vm,llvm,vm_opt,
//!     llvm_opt,vm_verify,llvm_verify; the verify ways check each IR after
//!     every pass, 0190 §14); a program the compiler fails on is a compiler bug, one
//!     it rejects with a diagnostic a generator bug; outputs in
//!     .verify/fuzz_<seed>/. --with adds parts of the language (0190 S17):
//!     classes for generics and type classes, values for records,
//!     closures as values, Arrays, Maps and Either, effects for user
//!     effects and handlers, async for tasks and channels under one
//!     run_async, modules for a module beside main (each case a folder),
//!     order for functions written before the ones they call, bigints for
//!     Ints that need all 64 bits; outputs then
//!     in .verify/fuzz_<seed>_<parts>/. --reruns runs each case the ways agree
//!     on n more times on each way and reports one whose output changes
//! cargo xtask fuzz reduce <case.flx | case folder> [--ways <w,…>] [--jobs <n>]
//!                         [--timeout <seconds>]
//!     shrink a case to a small program the cheapest pair of ways that
//!     disagreed on it still disagrees on the same way, or the compiler
//!     still fails on the same way; writes <case>.min.flx beside it, or
//!     the folder <case>.min/ when its module is still needed
//! cargo xtask ownership [--ways <w,…>] [--jobs <n>] [<dir|file>…]
//!     compare the ownership checker, `src/aether/verify.rs`, with its Lean
//!     model in proofs/aether on every plan the compiler makes for the .flx
//!     files under examples/, tests/ and lib/ (default vm,vm_opt,llvm,
//!     llvm_opt); needs Lean, see proofs/README.md; exits 1 when they
//!     disagree; outputs in .verify/ownership/ (`ownership.rs`)
//! cargo xtask bisect-opt <fixture> [--way vm_opt|llvm_opt] [--timeout <seconds>]
//!                        [--flux <path>]
//!     find the optimizing rewrite that makes the opt way differ from the
//!     plain way, with --opt-bisect-limit; report in .verify/bisect_<name>/
//! cargo xtask sanitize [--thread] [--ways <w,…>] [<dir>…]
//!     the native ways (default llvm,llvm_opt) over tests/parity with the C
//!     runtime built with ASan and UBSan, or with --thread TSan; report in
//!     .verify/sanitize/ (.verify/sanitize-thread/)
//! cargo xtask scale [--flux <path>] [<test>...]
//!     compile generated programs of growing size and fail a compiler count
//!     that grows faster than its limit (`scale.rs`); outputs in
//!     .verify/scale/
//! cargo xtask affected [<base ref>] [--path <path>]... [--dry-run] [-- <nextest args>]
//!     run the tests the changed files are likely to break: staged, unstaged
//!     and untracked files, plus with a base ref everything committed since
//!     it, or the --path ones instead; --dry-run prints the command
//! cargo xtask phase <phase>... [--dry-run] [-- <nextest args>]
//! cargo xtask phase --list
//!     run the tests for compiler phases (`affected.rs`)
//! cargo xtask issues sync [--only <KI-nnn>] [--apply]
//!     copy the open KIs of docs/known_issues.md to GitHub issues: create,
//!     update and reopen them, and close the issue of a KI that moved to
//!     the resolved file; only prints the changes without --apply; --only
//!     takes one KI and prints its issue's text; needs `gh`, signed in
//!     (`issues.rs`)
//! cargo xtask bench <benchmark | core | extended | effects | classic | runtime | all> [--runs <n>] [--warmup <n>]
//!                   [--full] [--save-baseline] [--no-check] [--no-readme]
//!                   [--report-file <path>] [--no-vm] [--no-native] [--vms] [--no-build]
//! cargo xtask bench <benchmark> --profile vm|native [--full] [--no-build]
//!     time benchmarks/ on the Flux VM, as a native binary and as every
//!     port with a toolchain on this machine (a port that fails to build
//!     stops the run), with hyperfine (between 3 and
//!     50 runs unless --runs), at each benchmark's smoke size or with
//!     --full its full one (`bench/table.rs`); each case first runs once and must print
//!     what the VM prints (--no-check skips that), and that VM run writes
//!     flux --metrics; compares with benchmarks/baselines/<os>-<arch>/
//!     (Mann–Whitney p, geomean), writes target/bench/<name>.md and the
//!     README block; an effects benchmark also times its direct-style
//!     twin and reports the effect overhead; --profile records a samply
//!     profile instead (`bench/`)
//! cargo xtask bench compile [<benchmark | group | all>] [--runs <n>] [--warmup <n>]
//!                           [--save-baseline] [--report-file <path>] [--no-build]
//!     time compiling each benchmark program and its twin, flux <program>
//!     --dump-cfg -O --no-cache, plain and with --verify-each in one
//!     hyperfine run; reports instructions, memory and what --verify-each
//!     adds, compares with benchmarks/baselines/<os>-<arch>/compile.json
//!     (compile_<target>.json for a part), and writes
//!     target/bench/compile.md (`bench/compile.rs`)
//! cargo xtask bench stats-diff <base.json> <head.json>
//!     compare two flux --stats-json files phase by phase, with the counts
//!     that changed (`bench/stats_diff.rs`)
//! ```
//!
//! Relative paths are taken from the repository root.

mod affected;
mod bench;
mod bisect;
mod census;
mod compare;
mod fuzz;
mod gate;
mod issues;
mod ki_format;
mod metrics;
mod outcome;
mod ownership;
mod parity;
mod proc;
mod rewrite;
mod rng;
mod sanitize;
mod scale;
mod store;
mod sweep;
mod text;
mod tidy;
mod verify;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use sweep::Mode;

const USAGE: &str = "usage:
  cargo xtask verify <tag> [--base <tag> [--cmp | --cmp=structure] [--accept-metrics]] [--only <checks> | --skip <checks>] [--skip-suite] [--skip-sweeps] [--det-sample <n>] [--jobs <n>]
  cargo xtask gate <tag> [--base <tag>] [--cmp | --cmp=structure] [--examples <dir>]... [--ways <w,...>] [--fuzz <seeds>] [--fuzz-with <parts>] [--bench <target>] [--only <steps> | --skip <steps>] [--dry-run]
  cargo xtask sweep --out <dir> [--mode cfg|core|core-opt|aether|lir|cache] [--files <list>] [--jobs <n>] [--timeout <seconds>] [--flux <path>] [--determinism] [--shuffle] [--shuffle-seed <n>]
  cargo xtask compare <base sweep dir> <head sweep dir> [--content]
  cargo xtask prune [--keep <n>] [--keep-tag <tag>]... [--yes]
  cargo xtask census [--tag <tag>] [--base <tag>] [--jobs <n>] [--ways <w,...>] [--allow network] [<dir>...]
  cargo xtask rewrite [--kind reorder|rename|let-wrap|all] [--seed <n>] [--ways <w,...>] [--jobs <n>] [<dir|file>...]
  cargo xtask fuzz [--seed <n>] [--count <n>] [--ways <w,...>] [--jobs <n>] [--gen-only] [--with classes,values,effects,async,modules,order,bigints] [--reruns <n>]
  cargo xtask fuzz reduce <case.flx | case folder> [--ways <w,...>] [--jobs <n>] [--timeout <seconds>]
  cargo xtask ownership [--ways <w,...>] [--jobs <n>] [<dir|file>...]
  cargo xtask bisect-opt <fixture> [--way vm_opt|llvm_opt] [--timeout <seconds>] [--flux <path>]
  cargo xtask sanitize [--thread] [--ways <w,...>] [<dir>...]
  cargo xtask scale [--flux <path>] [<test>...]
  cargo xtask affected [<base ref>] [--path <path>]... [--dry-run] [-- <nextest args>]
  cargo xtask phase <phase>... [--dry-run] [-- <nextest args>] | --list
  cargo xtask issues sync [--only <KI-nnn>] [--apply]
  cargo xtask bench <benchmark | core | extended | effects | classic | runtime | all> [--runs <n>] [--warmup <n>] [--full] [--save-baseline] [--no-check] [--no-readme] [--report-file <path>] [--no-vm] [--no-native] [--vms] [--no-build]
  cargo xtask bench <benchmark> --profile vm|native [--full] [--no-build]
  cargo xtask bench compile [<benchmark | group | all>] [--runs <n>] [--warmup <n>] [--save-baseline] [--report-file <path>] [--no-build]
  cargo xtask bench stats-diff <base.json> <head.json>
  cargo xtask tidy";

fn main() -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the repository root")
        .to_path_buf();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&root, &args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::from(2)
        }
    }
}

/// Runs the command; `Ok(false)` means it ran and found a failure.
fn dispatch(root: &Path, args: &[String]) -> Result<bool, String> {
    let (command, rest) = args.split_first().ok_or(USAGE)?;
    // Everything after `--` goes to nextest, for the commands that run it.
    let (rest, passthrough) = match rest.iter().position(|a| a == "--") {
        Some(at) => (&rest[..at], &rest[at + 1..]),
        None => (rest, &[][..]),
    };
    if !passthrough.is_empty() && !matches!(command.as_str(), "affected" | "phase") {
        return Err(format!("{command} takes no arguments after --\n{USAGE}"));
    }
    let mut args = Args::new(rest);
    match command.as_str() {
        "verify" => {
            let cmp = match (args.flag("--cmp"), args.flag("--cmp=structure")) {
                (false, false) => verify::Cmp::Off,
                (true, false) => verify::Cmp::Any,
                (false, true) => verify::Cmp::Structure,
                (true, true) => return Err(format!("--cmp or --cmp=structure, not both\n{USAGE}")),
            };
            let base = args.value("--base")?;
            let accept_metrics = args.flag("--accept-metrics");
            let only = args.values("--only")?;
            let mut skip = args.values("--skip")?;
            if args.flag("--skip-suite") {
                skip.push("suite".into());
            }
            if args.flag("--skip-sweeps") {
                skip.push("sweeps".into());
            }
            let checks = verify::choose_checks(&only, &skip, base.is_some(), cmp, accept_metrics)
                .map_err(|e| format!("{e}\n{USAGE}"))?;
            let options = verify::Options {
                base,
                cmp,
                checks,
                det_sample: args.number("--det-sample")?.unwrap_or(50),
                jobs: args.number("--jobs")?.unwrap_or_else(sweep::default_jobs).max(1),
                accept_metrics,
                tag: args.positional()?.ok_or(USAGE)?,
            };
            args.finish()?;
            verify::run_verify(root, &options)
        }
        "gate" => {
            let options = gate_options(&mut args)?;
            args.finish()?;
            gate::run_gate(root, &options)
        }
        "sweep" => {
            let mode_name = args.value("--mode")?;
            let cache = mode_name.as_deref() == Some("cache");
            let mode = match mode_name.filter(|_| !cache) {
                Some(name) => Mode::parse(&name).ok_or(format!("unknown mode {name}"))?,
                None => Mode::Cfg,
            };
            let options = sweep::Options {
                out_dir: resolve(root, &args.value("--out")?.ok_or(USAGE)?),
                mode,
                files: args.value("--files")?.map(|f| resolve(root, &f)),
                jobs: args.number("--jobs")?.unwrap_or_else(sweep::default_jobs),
                timeout: Duration::from_secs(args.number("--timeout")?.unwrap_or(120) as u64),
                flux: args
                    .value("--flux")?
                    .map(|f| resolve(root, &f))
                    .unwrap_or_else(|| verify::flux_binary(root)),
                shuffle_seed: None,
            };
            let determinism = args.flag("--determinism");
            let shuffle = args.flag("--shuffle");
            let seed = args.number("--shuffle-seed")?.map(|n| n as u64);
            args.finish()?;
            let options = sweep::Options {
                shuffle_seed: (shuffle || seed.is_some())
                    .then(|| seed.unwrap_or(sweep::DEFAULT_SHUFFLE_SEED)),
                ..options
            };
            if cache {
                if !determinism {
                    return Err(format!(
                        "--mode cache only checks determinism: add --determinism\n{USAGE}"
                    ));
                }
                if options.shuffle_seed.is_some() {
                    return Err(format!(
                        "--mode cache runs programs and has no dumps to shuffle\n{USAGE}"
                    ));
                }
                return sweep::cache_determinism(root, &options);
            }
            if determinism {
                return sweep::determinism(root, &options);
            }
            sweep::run(root, &options)?;
            Ok(true)
        }
        "compare" => {
            let content = args.flag("--content");
            let base = args.positional()?.ok_or(USAGE)?;
            let head = args.positional()?.ok_or(USAGE)?;
            args.finish()?;
            let comparison =
                compare::run(root, &resolve(root, &base), &resolve(root, &head), content, None)?;
            Ok(!comparison.failed && comparison.changed.is_empty())
        }
        "census" => {
            let options = census::Options {
                tag: args.value("--tag")?.unwrap_or_else(|| "latest".to_string()),
                base: args.value("--base")?,
                jobs: args.number("--jobs")?.unwrap_or(4).max(1),
                ways: args.value("--ways")?,
                allow: args.values("--allow")?,
                dirs: std::iter::from_fn(|| args.positional().transpose())
                    .collect::<Result<_, _>>()?,
            };
            args.finish()?;
            census::run_census(root, &options)
        }
        "rewrite" => {
            let options = rewrite_options(&mut args)?;
            args.finish()?;
            rewrite::run_rewrite(root, &options)
        }
        "fuzz" => match fuzz_command(&mut args)? {
            FuzzCommand::Run(options) => fuzz::run_fuzz(root, &options),
            FuzzCommand::Reduce(options) => fuzz::run_reduce(root, &options),
        },
        "ownership" => {
            let options = ownership_options(&mut args)?;
            args.finish()?;
            ownership::run_ownership(root, &options)
        }
        "bisect-opt" => {
            let way = args.value("--way")?.unwrap_or_else(|| "vm_opt".to_string());
            let options = bisect::Options {
                way: bisect::Way::parse(&way)
                    .ok_or(format!("--way is vm_opt or llvm_opt, not {way}\n{USAGE}"))?,
                timeout: Duration::from_secs(args.number("--timeout")?.unwrap_or(60) as u64),
                flux: args
                    .value("--flux")?
                    .map_or_else(|| verify::flux_binary(root), |f| resolve(root, &f)),
                fixture: args.positional()?.ok_or(USAGE)?,
            };
            args.finish()?;
            bisect::run_bisect(root, &options)
        }
        "sanitize" => {
            let ways = args.value("--ways")?.unwrap_or_else(|| "llvm,llvm_opt".to_string());
            let thread = args.flag("--thread");
            let mut dirs = Vec::new();
            while let Some(dir) = args.positional()? {
                dirs.push(dir);
            }
            if dirs.is_empty() {
                dirs.push("tests/parity".to_string());
            }
            args.finish()?;
            sanitize::run_sanitize(root, &sanitize::Options { ways, dirs, thread })
        }
        "scale" => {
            let flux = args.value("--flux")?.map(|f| resolve(root, &f));
            let names =
                std::iter::from_fn(|| args.positional().transpose()).collect::<Result<_, _>>()?;
            args.finish()?;
            scale::run_scale(root, &scale::Options { flux, names })
        }
        "prune" => {
            let keep = args.number("--keep")?.unwrap_or(5);
            let keep_tags = args.values("--keep-tag")?;
            let yes = args.flag("--yes");
            args.finish()?;
            Ok(store::prune(root, keep, &keep_tags, yes))
        }
        "affected" => {
            let dry_run = args.flag("--dry-run");
            let paths = args.values("--path")?;
            let base = args.positional()?;
            args.finish()?;
            if base.is_some() && !paths.is_empty() {
                return Err(format!("a base ref or --path, not both\n{USAGE}"));
            }
            let repo = affected::Repo::load(root)?;
            let paths = if paths.is_empty() {
                affected::changed_paths(root, base.as_deref())?
            } else {
                paths
            };
            let selection = affected::select_for_paths(&repo, &paths);
            affected::run_selection(root, &selection, passthrough, dry_run)
        }
        "phase" => {
            if args.flag("--list") {
                args.finish()?;
                println!("{}", affected::phase_names().join("\n"));
                return Ok(true);
            }
            let dry_run = args.flag("--dry-run");
            let phases: Vec<String> =
                std::iter::from_fn(|| args.positional().transpose()).collect::<Result<_, _>>()?;
            args.finish()?;
            if phases.is_empty() {
                return Err(format!(
                    "name a phase: {}\n{USAGE}",
                    affected::phase_names().join(" ")
                ));
            }
            let repo = affected::Repo::load(root)?;
            let selection = affected::select_for_phases(&repo, &phases)?;
            affected::run_selection(root, &selection, passthrough, dry_run)
        }
        "bench" => {
            if args.flag("--help") | args.flag("-h") {
                println!("{USAGE}");
                return Ok(true);
            }
            if args.flag("stats-diff") {
                let usage = || format!("bench stats-diff: which two files?\n{USAGE}");
                let base = args.positional()?.ok_or_else(usage)?;
                let head = args.positional()?.ok_or_else(usage)?;
                args.finish()?;
                return bench::stats_diff::run(root, &resolve(root, &base), &resolve(root, &head));
            }
            if args.flag("compile") {
                let options = bench::compile::Options {
                    runs: args.number("--runs")?,
                    warmup: args.number("--warmup")?.unwrap_or(1),
                    save_baseline: args.flag("--save-baseline"),
                    report_file: args.value("--report-file")?.map(|f| resolve(root, &f)),
                    build: !args.flag("--no-build"),
                    target: args.positional()?.unwrap_or_else(|| "all".to_string()),
                };
                args.finish()?;
                return bench::compile::run(root, &options);
            }
            let profile = match args.value("--profile")? {
                Some(way) => Some(
                    bench::ProfileWay::parse(&way)
                        .ok_or(format!("--profile is vm or native, not {way}\n{USAGE}"))?,
                ),
                None => None,
            };
            let options = bench::Options {
                runs: args.number("--runs")?,
                warmup: args.number("--warmup")?.unwrap_or(1),
                full: args.flag("--full"),
                save_baseline: args.flag("--save-baseline"),
                check: !args.flag("--no-check"),
                readme: !args.flag("--no-readme"),
                report_file: args.value("--report-file")?.map(|f| resolve(root, &f)),
                // `--no-flux-native` is bench.sh's name for it.
                native: !(args.flag("--no-native") | args.flag("--no-flux-native")),
                vm: !args.flag("--no-vm"),
                vms: args.flag("--vms"),
                build: !args.flag("--no-build"),
                profile,
                target: args.positional()?.ok_or(USAGE)?,
            };
            args.finish()?;
            bench::run_bench(root, &options)
        }
        "issues" => {
            if !args.flag("sync") {
                return Err(format!("issues: only `issues sync` exists\n{USAGE}"));
            }
            let options =
                issues::Options { only: args.value("--only")?, apply: args.flag("--apply") };
            args.finish()?;
            issues::sync(root, &options)
        }
        "tidy" => {
            args.finish()?;
            tidy::run(root)
        }
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(true)
        }
        other => Err(format!("unknown command {other}\n{USAGE}")),
    }
}

fn rewrite_options(args: &mut Args) -> Result<rewrite::Options, String> {
    let kind = args.value("--kind")?.unwrap_or_else(|| "all".to_string());
    let mut options = rewrite::Options {
        kinds: rewrite::Kind::parse(&kind).ok_or(format!("unknown kind {kind}\n{USAGE}"))?,
        seed: args.number("--seed")?.unwrap_or(1) as u64,
        ways: args.value("--ways")?.unwrap_or_else(|| rewrite::DEFAULT_WAYS.to_string()),
        jobs: args.number("--jobs")?.unwrap_or_else(sweep::default_jobs),
        // After the options, so their values are not taken as paths.
        paths: std::iter::from_fn(|| args.positional().transpose()).collect::<Result<_, _>>()?,
    };
    if options.paths.is_empty() {
        options.paths = rewrite::DEFAULT_PATHS.map(String::from).to_vec();
    }
    Ok(options)
}

fn ownership_options(args: &mut Args) -> Result<ownership::Options, String> {
    let ways = args.value("--ways")?.unwrap_or_else(|| ownership::DEFAULT_WAYS.to_string());
    let mut options = ownership::Options {
        ways: ownership::Way::parse_list(&ways).map_err(|e| format!("{e}\n{USAGE}"))?,
        jobs: args.number("--jobs")?.unwrap_or_else(sweep::default_jobs).max(1),
        // After the options, so their values are not taken as paths.
        paths: std::iter::from_fn(|| args.positional().transpose()).collect::<Result<_, _>>()?,
    };
    if options.paths.is_empty() {
        options.paths = ownership::DEFAULT_PATHS.map(String::from).to_vec();
    }
    Ok(options)
}

fn gate_options(args: &mut Args) -> Result<gate::Options, String> {
    let cmp = match (args.flag("--cmp"), args.flag("--cmp=structure")) {
        (false, false) => verify::Cmp::Off,
        (true, false) => verify::Cmp::Any,
        (false, true) => verify::Cmp::Structure,
        (true, true) => return Err(format!("--cmp or --cmp=structure, not both\n{USAGE}")),
    };
    let base = args.value("--base")?;
    if cmp != verify::Cmp::Off && base.is_none() {
        return Err(format!("--cmp compares with a base: add --base <tag>\n{USAGE}"));
    }
    let examples = args.values("--examples")?;
    let stages = gate::choose_stages(&args.values("--only")?, &args.values("--skip")?)
        .map_err(|e| format!("{e}\n{USAGE}"))?;
    Ok(gate::Options {
        base,
        cmp,
        examples: (!examples.is_empty()).then_some(examples),
        ways: args.value("--ways")?.unwrap_or_else(|| gate::DEFAULT_WAYS.to_string()),
        seeds: match args.value("--fuzz")? {
            Some(list) => gate::parse_seeds(&list)?,
            None => gate::DEFAULT_SEEDS.to_vec(),
        },
        fuzz_with: args.value("--fuzz-with")?,
        bench: args.value("--bench")?.unwrap_or_else(|| gate::DEFAULT_BENCH.to_string()),
        stages,
        dry_run: args.flag("--dry-run"),
        // After the options, so their values are not taken as the tag.
        tag: args.positional()?.ok_or(USAGE)?,
    })
}

fn resolve(root: &Path, path: &str) -> PathBuf {
    root.join(path)
}

/// The arguments after the command; each accessor removes what it reads, so
/// `finish` can reject anything left over.
enum FuzzCommand {
    Run(fuzz::Options),
    Reduce(fuzz::ReduceOptions),
}

/// `fuzz`'s arguments: a run, or `reduce` and its case. The options are
/// read before the case, since an option's value is not a flag either.
fn fuzz_command(args: &mut Args) -> Result<FuzzCommand, String> {
    if args.flag("reduce") {
        let ways = args.value("--ways")?.unwrap_or_else(|| fuzz::DEFAULT_WAYS.to_string());
        let jobs = args.number("--jobs")?.unwrap_or(4).max(1);
        let timeout = Duration::from_secs(args.number("--timeout")?.unwrap_or(10) as u64);
        let case = args.positional()?.ok_or(format!("fuzz reduce: which case?\n{USAGE}"))?;
        args.finish()?;
        return Ok(FuzzCommand::Reduce(fuzz::ReduceOptions { case, ways, jobs, timeout }));
    }
    let options = fuzz::Options {
        seed: args.number("--seed")?.unwrap_or(1) as u64,
        count: args.number("--count")?.unwrap_or(50),
        ways: args.value("--ways")?.unwrap_or_else(|| fuzz::DEFAULT_WAYS.to_string()),
        jobs: args.number("--jobs")?.unwrap_or(1).max(1),
        gen_only: args.flag("--gen-only"),
        parts: match args.value("--with")? {
            Some(names) => fuzz::Parts::parse(&names)?,
            None => fuzz::Parts::NONE,
        },
        reruns: args.number("--reruns")?.unwrap_or(0),
    };
    args.finish()?;
    Ok(FuzzCommand::Run(options))
}

struct Args(Vec<String>);

impl Args {
    fn new(args: &[String]) -> Args {
        Args(args.to_vec())
    }

    fn flag(&mut self, name: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|a| a != name);
        self.0.len() != before
    }

    fn value(&mut self, name: &str) -> Result<Option<String>, String> {
        let Some(at) = self.0.iter().position(|a| a == name) else {
            return Ok(None);
        };
        if at + 1 >= self.0.len() {
            return Err(format!("{name} needs a value"));
        }
        let value = self.0.remove(at + 1);
        self.0.remove(at);
        Ok(Some(value))
    }

    /// Every value of an option that may repeat, in order.
    fn values(&mut self, name: &str) -> Result<Vec<String>, String> {
        let mut values = Vec::new();
        while let Some(value) = self.value(name)? {
            values.push(value);
        }
        Ok(values)
    }

    fn number(&mut self, name: &str) -> Result<Option<usize>, String> {
        self.value(name)?
            .map(|v| v.parse().map_err(|_| format!("{name}: not a number: {v}")))
            .transpose()
    }

    /// The first argument that is not an option.
    fn positional(&mut self) -> Result<Option<String>, String> {
        match self.0.iter().position(|a| !a.starts_with("--")) {
            Some(at) => Ok(Some(self.0.remove(at))),
            None => Ok(None),
        }
    }

    fn finish(&self) -> Result<(), String> {
        match self.0.first() {
            Some(extra) => Err(format!("unexpected argument {extra}\n{USAGE}")),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fuzz(args: &[&str]) -> Result<FuzzCommand, String> {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        fuzz_command(&mut Args::new(&args))
    }

    #[test]
    fn a_fuzz_option_value_is_not_a_subcommand() {
        let Ok(FuzzCommand::Run(run)) = fuzz(&["--seed", "1", "--count", "200", "--jobs", "4"])
        else {
            panic!("a run");
        };
        assert_eq!((run.seed, run.count, run.jobs), (1, 200, 4));
    }

    #[test]
    fn with_names_the_parts_a_run_adds() {
        let Ok(FuzzCommand::Run(run)) = fuzz(&["--with", "classes", "--seed", "2"]) else {
            panic!("a run");
        };
        assert_eq!((run.seed, run.parts), (2, fuzz::Parts { classes: true, ..fuzz::Parts::NONE }));
        let Ok(FuzzCommand::Run(run)) = fuzz(&["--with", "classes,values"]) else {
            panic!("a run");
        };
        assert_eq!(run.parts, fuzz::Parts { classes: true, values: true, ..fuzz::Parts::NONE });
        let Ok(FuzzCommand::Run(run)) = fuzz(&["--with", "effects"]) else { panic!("a run") };
        assert!(run.parts.effects && !run.parts.values);
        let Ok(FuzzCommand::Run(run)) = fuzz(&["--with", "async"]) else { panic!("a run") };
        assert_eq!(run.parts, fuzz::Parts { async_: true, ..fuzz::Parts::NONE });
        assert_eq!(run.reruns, 0);
        let Ok(FuzzCommand::Run(run)) = fuzz(&["--with", "async", "--reruns", "10"]) else {
            panic!("a run")
        };
        assert_eq!(run.reruns, 10);
        let Ok(FuzzCommand::Run(run)) = fuzz(&["--with", "async,modules"]) else { panic!("a run") };
        assert_eq!(run.parts, fuzz::Parts { async_: true, modules: true, ..fuzz::Parts::NONE });
        let Ok(FuzzCommand::Run(run)) = fuzz(&["--seed", "2"]) else { panic!("a run") };
        assert_eq!(run.parts, fuzz::Parts::NONE);
        assert!(fuzz(&["--with", "nope"]).is_err());
    }

    fn gate(args: &[&str]) -> Result<gate::Options, String> {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let mut args = Args::new(&args);
        let options = gate_options(&mut args)?;
        args.finish()?;
        Ok(options)
    }

    #[test]
    fn a_gate_takes_its_tag_wherever_the_options_are() {
        let Ok(options) = gate(&["--base", "perf-gaps", "t8", "--cmp", "--fuzz-with", "effects"])
        else {
            panic!("a gate");
        };
        assert_eq!(options.tag, "t8");
        assert_eq!(options.base.as_deref(), Some("perf-gaps"));
        assert_eq!(options.cmp, verify::Cmp::Any);
        assert_eq!(options.fuzz_with.as_deref(), Some("effects"));
        assert_eq!(options.seeds, gate::DEFAULT_SEEDS);
        assert_eq!(options.examples, None);
        assert_eq!(options.stages, gate::Stage::ALL);
        let Ok(options) =
            gate(&["t9", "--examples", "a", "--examples", "b", "--fuzz", "4", "--skip", "bench"])
        else {
            panic!("a gate");
        };
        assert_eq!(options.examples, Some(vec!["a".to_string(), "b".to_string()]));
        assert_eq!(options.seeds, [4]);
        assert!(!options.stages.contains(&gate::Stage::Bench));
        assert!(gate(&["t8", "--cmp"]).is_err(), "--cmp needs --base");
        assert!(gate(&["--base", "b"]).is_err(), "a gate needs a tag");
        assert!(gate(&["t8", "extra"]).is_err());
    }

    #[test]
    fn reduce_takes_its_case_wherever_the_options_are() {
        for args in [
            &["reduce", "--ways", "vm,vm_opt", "case.flx"][..],
            &["reduce", "case.flx", "--ways", "vm,vm_opt"],
            &["--ways", "vm,vm_opt", "reduce", "case.flx"],
        ] {
            let Ok(FuzzCommand::Reduce(reduce)) = fuzz(args) else {
                panic!("a reduce: {args:?}");
            };
            assert_eq!((reduce.case.as_str(), reduce.ways.as_str()), ("case.flx", "vm,vm_opt"));
        }
        assert!(fuzz(&["shrink", "case.flx"]).is_err());
        assert!(fuzz(&["reduce"]).is_err());
    }
}
