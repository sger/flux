//! `cargo xtask gate`: a change's checks before it is accepted, in one
//! command. In order, each stopping the run when it fails:
//!
//! 1. parity: the change's examples (`.verify/<tag>/` unless `--examples`)
//!    with `parity-check`;
//! 2. test: `cargo test-all`;
//! 3. verify: `cargo xtask verify <tag>`, without its suite, which step 2 ran;
//! 4. fuzz: `cargo xtask fuzz` for each seed;
//! 5. bench: `cargo xtask bench <target> --full --no-vm --no-readme`.
//!
//! Each step runs the command a developer would type, so a failure can be
//! run again on its own from the line the step prints.

use std::path::Path;
use std::process::Command;

use crate::outcome::{Outcome, Steps};
use crate::verify::{self, Cmp};
use crate::{proc, store};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Parity,
    Test,
    Verify,
    Fuzz,
    Bench,
}

impl Stage {
    pub const ALL: [Stage; 5] =
        [Stage::Parity, Stage::Test, Stage::Verify, Stage::Fuzz, Stage::Bench];

    pub fn name(self) -> &'static str {
        match self {
            Stage::Parity => "parity",
            Stage::Test => "test",
            Stage::Verify => "verify",
            Stage::Fuzz => "fuzz",
            Stage::Bench => "bench",
        }
    }

    fn parse(name: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|stage| stage.name() == name)
    }
}

pub const DEFAULT_WAYS: &str = "vm,llvm,llvm_heap";
pub const DEFAULT_SEEDS: [u64; 2] = [1, 2];
pub const DEFAULT_BENCH: &str = "all";

#[derive(Debug, PartialEq)]
pub struct Options {
    pub tag: String,
    pub base: Option<String>,
    pub cmp: Cmp,
    /// The folders `parity` checks; `None` is `.verify/<tag>/`.
    pub examples: Option<Vec<String>>,
    pub ways: String,
    pub seeds: Vec<u64>,
    pub fuzz_with: Option<String>,
    pub bench: String,
    pub stages: Vec<Stage>,
    /// Print the commands and run none.
    pub dry_run: bool,
}

/// The stages `--only` names, or all but those `--skip` names.
pub fn choose_stages(only: &[String], skip: &[String]) -> Result<Vec<Stage>, String> {
    let parse = |names: &[String]| -> Result<Vec<Stage>, String> {
        names
            .iter()
            .flat_map(|list| list.split(','))
            .map(|name| {
                Stage::parse(name.trim()).ok_or_else(|| {
                    let known: Vec<&str> = Stage::ALL.iter().map(|s| s.name()).collect();
                    format!("unknown step {name}: one of {}", known.join(", "))
                })
            })
            .collect()
    };
    match (only.is_empty(), skip.is_empty()) {
        (false, false) => Err("--only or --skip, not both".into()),
        (false, true) => {
            let only = parse(only)?;
            Ok(Stage::ALL.into_iter().filter(|s| only.contains(s)).collect())
        }
        (true, _) => {
            let skip = parse(skip)?;
            Ok(Stage::ALL.into_iter().filter(|s| !skip.contains(s)).collect())
        }
    }
}

pub fn parse_seeds(list: &str) -> Result<Vec<u64>, String> {
    list.split(',')
        .map(|seed| seed.trim().parse().map_err(|_| format!("--fuzz: not a seed: {seed}")))
        .collect()
}

/// Who runs a step's command: cargo, or this xtask binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Cargo,
    Xtask,
}

#[derive(Debug, PartialEq)]
pub struct Planned {
    pub stage: Stage,
    pub program: Program,
    pub args: Vec<String>,
}

/// What the run will do: every command, in order, and why a stage that
/// runs nothing is empty.
pub fn plan(options: &Options, examples: &[String]) -> (Vec<Planned>, Vec<(Stage, String)>) {
    let mut planned = Vec::new();
    let mut empty = Vec::new();
    let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    for &stage in &options.stages {
        let mut add = |program, args| planned.push(Planned { stage, program, args });
        match stage {
            Stage::Parity => {
                if examples.is_empty() {
                    empty.push((stage, format!("no .flx files in .verify/{}/", options.tag)));
                }
                for dir in examples {
                    let mut line = args(&["run", "--features", "llvm", "--", "parity-check"]);
                    line.extend([dir.clone(), "--ways".into(), options.ways.clone()]);
                    add(Program::Cargo, line);
                }
            }
            Stage::Test => add(Program::Cargo, args(&["test-all"])),
            Stage::Verify => {
                let mut line = vec!["verify".to_string(), options.tag.clone()];
                if let Some(base) = &options.base {
                    line.extend(["--base".into(), base.clone()]);
                }
                match options.cmp {
                    Cmp::Off => {}
                    Cmp::Any => line.push("--cmp".into()),
                    Cmp::Structure => line.push("--cmp=structure".into()),
                }
                line.push("--skip-suite".into());
                add(Program::Xtask, line);
            }
            Stage::Fuzz => {
                for seed in &options.seeds {
                    let mut line = vec!["fuzz".to_string(), "--seed".into(), seed.to_string()];
                    if let Some(parts) = &options.fuzz_with {
                        line.extend(["--with".into(), parts.clone()]);
                    }
                    add(Program::Xtask, line);
                }
            }
            Stage::Bench => {
                let mut line = vec!["bench".to_string(), options.bench.clone()];
                line.extend(args(&["--full", "--no-vm", "--no-readme"]));
                add(Program::Xtask, line);
            }
        }
    }
    (planned, empty)
}

/// `.verify/<tag>/` when it holds a `.flx` file, as a change's examples do.
fn default_examples(root: &Path, tag: &str) -> Vec<String> {
    let dir = root.join(".verify").join(tag);
    let has_flx =
        |dir: &Path| walk(dir).into_iter().any(|path| path.extension().is_some_and(|e| e == "flx"));
    if dir.is_dir() && has_flx(&dir) { vec![format!(".verify/{tag}")] } else { Vec::new() }
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else {
            found.push(path);
        }
    }
    found
}

pub fn run_gate(root: &Path, options: &Options) -> Result<bool, String> {
    let examples = match &options.examples {
        Some(dirs) => dirs.clone(),
        None => default_examples(root, &options.tag),
    };
    let (planned, empty) = plan(options, &examples);
    if options.dry_run {
        for (stage, why) in &empty {
            println!("# {}: {why}", stage.name());
        }
        for step in &planned {
            let program = match step.program {
                Program::Cargo => "cargo",
                Program::Xtask => "cargo xtask",
            };
            println!("{program} {}", step.args.join(" "));
        }
        return Ok(true);
    }
    let xtask = std::env::current_exe().map_err(|e| format!("this xtask binary: {e}"))?;
    let mut outcome = Outcome::new();
    let mut steps = Steps::new(planned.len());
    let mut failed = false;
    // The summary lists the stages in their order, whether they ran or not.
    for stage in Stage::ALL {
        if !options.stages.contains(&stage) {
            outcome.skip(stage.name(), format!("{}: --skip or --only", stage.name()));
            continue;
        }
        for (_, why) in empty.iter().filter(|(s, _)| *s == stage) {
            outcome.skip(stage.name(), format!("{}: {why}", stage.name()));
        }
        for step in planned.iter().filter(|p| p.stage == stage) {
            let line = format!("{} {}", stage.name(), step.args.join(" "));
            if failed {
                outcome.skip(stage.name(), format!("{line}: an earlier step failed"));
                continue;
            }
            let mut cmd = match step.program {
                Program::Cargo => verify::cargo(),
                Program::Xtask => Command::new(&xtask),
            };
            cmd.current_dir(root).args(&step.args);
            let started = steps.start(&line);
            let code = proc::run(&mut cmd).map_err(|e| format!("{line}: {e}"))?;
            outcome.record(stage.name(), code == 0, line, started.elapsed());
            failed = code != 0;
        }
    }
    let logs = store::display(&root.join(".verify").join(&options.tag));
    outcome.print(&format!("gate {}", options.tag), &logs, None);
    Ok(!outcome.failed())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> Options {
        Options {
            tag: "t8".into(),
            base: Some("perf-gaps".into()),
            cmp: Cmp::Any,
            examples: None,
            ways: DEFAULT_WAYS.into(),
            seeds: DEFAULT_SEEDS.to_vec(),
            fuzz_with: Some("effects,async".into()),
            bench: DEFAULT_BENCH.into(),
            stages: Stage::ALL.to_vec(),
            dry_run: false,
        }
    }

    fn lines(planned: &[Planned]) -> Vec<String> {
        planned.iter().map(|p| format!("{:?} {}", p.program, p.args.join(" "))).collect()
    }

    #[test]
    fn a_gate_runs_parity_tests_verify_fuzz_then_bench() {
        let (planned, empty) = plan(&options(), &[".verify/t8".into()]);
        assert!(empty.is_empty());
        assert_eq!(
            lines(&planned),
            [
                "Cargo run --features llvm -- parity-check .verify/t8 --ways vm,llvm,llvm_heap",
                "Cargo test-all",
                "Xtask verify t8 --base perf-gaps --cmp --skip-suite",
                "Xtask fuzz --seed 1 --with effects,async",
                "Xtask fuzz --seed 2 --with effects,async",
                "Xtask bench all --full --no-vm --no-readme",
            ]
        );
    }

    #[test]
    fn a_gate_without_examples_says_why_parity_is_empty() {
        let (planned, empty) = plan(&options(), &[]);
        assert_eq!(planned[0].stage, Stage::Test);
        assert_eq!(empty, [(Stage::Parity, "no .flx files in .verify/t8/".to_string())]);
    }

    #[test]
    fn only_and_skip_choose_the_stages() {
        let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            choose_stages(&[], &names(&["bench,fuzz"])),
            Ok(vec![Stage::Parity, Stage::Test, Stage::Verify])
        );
        assert_eq!(
            choose_stages(&names(&["verify", "parity"]), &[]),
            Ok(vec![Stage::Parity, Stage::Verify])
        );
        assert!(choose_stages(&names(&["test"]), &names(&["bench"])).is_err());
        assert!(choose_stages(&[], &names(&["lint"])).is_err());
        assert_eq!(parse_seeds("1, 2,7"), Ok(vec![1, 2, 7]));
        assert!(parse_seeds("1,x").is_err());
    }

    #[test]
    fn a_plain_gate_passes_no_base_and_fuzzes_every_part_off() {
        let options =
            Options { base: None, cmp: Cmp::Off, fuzz_with: None, seeds: vec![3], ..options() };
        let (planned, _) = plan(&options, &[]);
        assert_eq!(
            lines(&planned),
            [
                "Cargo test-all",
                "Xtask verify t8 --skip-suite",
                "Xtask fuzz --seed 3",
                "Xtask bench all --full --no-vm --no-readme",
            ]
        );
    }
}
