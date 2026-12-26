//! `cargo xtask ownership`: compare `src/aether/verify.rs` with the Lean model
//! of the same rules in `proofs/aether`, on the ownership plans the compiler
//! really makes. Needs Lean (`proofs/README.md`), which is why verify leaves
//! it out.
//!
//! Builds the Lean checker, which checks the model's examples too, and the
//! compiler. Then it compiles every `.flx` file with `--dump-aether=plans` on
//! each way, and gives the plans to `compare`, each different one once. A
//! prelude function has the same plan in every file, so that is well under one
//! in a hundred.
//!
//! Writes to `.verify/ownership/`:
//! - `plans.txt`: the plans compared, each with the first file and way it
//!   came from
//! - `report.txt`: what `compare` said

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use crate::proc::run;
use crate::store;
use crate::sweep::{Ran, classify, corpus_under, run_flux};
use crate::text::{diagnostic_codes, strip_ansi};
use crate::verify::{cargo, flux_binary};

pub const DEFAULT_WAYS: &str = "vm,vm_opt,llvm,llvm_opt";
pub const DEFAULT_PATHS: [&str; 3] = ["examples", "tests", "lib"];

const TIMEOUT: Duration = Duration::from_secs(120);

pub struct Options {
    pub ways: Vec<Way>,
    pub jobs: usize,
    /// Files, or folders to look for them in.
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Way {
    Vm,
    VmOpt,
    Llvm,
    LlvmOpt,
}

impl Way {
    pub fn parse_list(names: &str) -> Result<Vec<Way>, String> {
        names
            .split(',')
            .map(|name| match name.trim() {
                "vm" => Ok(Way::Vm),
                "vm_opt" => Ok(Way::VmOpt),
                "llvm" => Ok(Way::Llvm),
                "llvm_opt" => Ok(Way::LlvmOpt),
                other => Err(format!("--ways takes {DEFAULT_WAYS}, not {other}")),
            })
            .collect()
    }

    fn name(self) -> &'static str {
        match self {
            Way::Vm => "vm",
            Way::VmOpt => "vm_opt",
            Way::Llvm => "llvm",
            Way::LlvmOpt => "llvm_opt",
        }
    }

    fn flags(self) -> &'static [&'static str] {
        match self {
            Way::Vm => &["--dump-aether=plans"],
            Way::VmOpt => &["-O", "--dump-aether=plans"],
            Way::Llvm => &["--native", "--dump-aether=plans"],
            Way::LlvmOpt => &["--native", "-O", "--dump-aether=plans"],
        }
    }
}

/// The different plans so far, by their line, each with the first run that
/// wrote it. The runs finish in any order, and the report must not depend on
/// it.
#[derive(Default)]
struct Plans(HashMap<String, usize>);

impl Plans {
    /// Adds the lines `flux` wrote in run number `run`; returns how many.
    fn add(&mut self, run: usize, stdout: &str) -> usize {
        let mut count = 0;
        for line in stdout.lines().filter(|l| l.starts_with("plan ") || l.starts_with("skip ")) {
            count += 1;
            match self.0.get_mut(line) {
                Some(first) => *first = run.min(*first),
                None => {
                    self.0.insert(line.to_string(), run);
                }
            }
        }
        count
    }

    /// The lines in the order of the runs, each function's name after the file
    /// and way it came from.
    fn labelled(&self, label: impl Fn(usize) -> String) -> String {
        let mut lines: Vec<(usize, &str)> =
            self.0.iter().map(|(line, run)| (*run, line.as_str())).collect();
        lines.sort_unstable();
        let mut out = String::new();
        for (run, line) in lines {
            if let Some((word, rest)) = line.split_once(' ') {
                out.push_str(&format!("{word} {}:{rest}\n", label(run)));
            }
        }
        out
    }
}

/// Whether a run ended as a compile does: with a program, or with errors in
/// it. Anything else would leave plans out without saying so.
fn ended_well(ran: &Ran) -> Result<(), &'static str> {
    let text = strip_ansi(&ran.stderr);
    match classify(ran.finished, ran.exit, &text, &diagnostic_codes(&text)) {
        "ok" | "error" => Ok(()),
        status => Err(status),
    }
}

/// Returns whether the two checkers agree on every plan.
pub fn run_ownership(root: &Path, options: &Options) -> Result<bool, String> {
    let files = corpus_under(root, &options.paths)?;
    let lean = root.join("proofs/aether");
    // First, since it is the one that may be missing.
    match run(Command::new("lake").current_dir(&lean).arg("build")) {
        Ok(0) => {}
        Ok(_) => return Err("lake build failed: see proofs/README.md, \"Read a failure\"".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err("this needs Lean, and lake isn't on the PATH; \
                 proofs/README.md, \"Run it\", says how to install it"
                .into());
        }
        Err(e) => return Err(format!("lake: {e}")),
    }
    let build = run(cargo().current_dir(root).args(["build", "--all-features", "--quiet"]))
        .map_err(|e| e.to_string())?;
    if build != 0 {
        return Err("cargo build failed".to_string());
    }

    let out = store::run_dir(root, "ownership")?;
    if out.exists() {
        fs::remove_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    // A copy, so that a build during the run doesn't change the compiler.
    let flux = crate::sweep::compiler_in(&out);
    fs::copy(flux_binary(root), &flux).map_err(|e| format!("copying the compiler: {e}"))?;

    let runs: Vec<(&str, Way)> = files
        .iter()
        .flat_map(|file| options.ways.iter().map(move |way| (file.as_str(), *way)))
        .collect();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let functions = AtomicUsize::new(0);
    let without = AtomicUsize::new(0);
    let plans = Mutex::new(Plans::default());
    let broken = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..options.jobs.max(1) {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some((file, way)) = runs.get(at) else { break };
                    let ran = run_flux(root, &flux, way.flags(), file, TIMEOUT);
                    let written = plans.lock().unwrap().add(at, &ran.stdout);
                    functions.fetch_add(written, Ordering::Relaxed);
                    if let Err(status) = ended_well(&ran) {
                        broken.lock().unwrap().push(format!("{status}\t{file}[{}]", way.name()));
                    } else if written == 0 {
                        without.fetch_add(1, Ordering::Relaxed);
                    }
                    let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if finished.is_multiple_of(100) || finished == runs.len() {
                        eprint!("\r   {finished} / {} compiles", runs.len());
                        let _ = io::stderr().flush();
                    }
                }
            });
        }
    });
    eprintln!();

    let plans = plans.into_inner().unwrap();
    if plans.0.is_empty() {
        return Err("the compiler wrote no plans, so nothing was compared".to_string());
    }
    let list = out.join("plans.txt");
    let text = plans.labelled(|at| format!("{}[{}]", runs[at].0, runs[at].1.name()));
    fs::write(&list, text).map_err(|e| format!("{}: {e}", list.display()))?;
    let input = fs::File::open(&list).map_err(|e| format!("{}: {e}", list.display()))?;
    let compare =
        lean.join(".lake/build/bin").join(format!("compare{}", std::env::consts::EXE_SUFFIX));
    let compared = Command::new(&compare)
        .stdin(input)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("{}: {e}", compare.display()))?;
    let report = String::from_utf8_lossy(&compared.stdout);
    fs::write(out.join("report.txt"), report.as_bytes()).map_err(|e| e.to_string())?;

    println!(
        "{} files on {} way(s): {} functions, {} different; {} compiles gave no plans, as the file has errors\n",
        files.len(),
        options.ways.len(),
        functions.into_inner(),
        plans.0.len(),
        without.into_inner(),
    );
    print!("{report}");
    let mut broken = broken.into_inner().unwrap();
    broken.sort();
    for line in &broken {
        println!("the compiler didn't finish\t{line}");
    }
    // 1 is a disagreement; anything else is `compare` itself failing.
    let agree = match compared.status.code() {
        Some(0) => true,
        Some(1) => false,
        _ => return Err(format!("compare failed: {}", compared.status)),
    };
    println!("\nout: {}", store::display(&out));
    if !agree {
        println!("proofs/README.md, \"Compare with the compiler\", says what a disagreement means");
    }
    Ok(agree && broken.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_is_kept_once_with_the_first_run_that_wrote_it() {
        let mut plans = Plans::default();
        assert_eq!(plans.add(2, "Compiling\nplan f ok 0 plain 0 ret 0\nskip main a handler\n"), 2);
        assert_eq!(plans.add(1, "plan f ok 0 plain 0 ret 0\n"), 1);
        assert_eq!(
            plans.labelled(|run| format!("file{run}")),
            "plan file1:f ok 0 plain 0 ret 0\nskip file2:main a handler\n"
        );
    }

    #[test]
    fn a_compile_that_did_not_finish_is_not_a_file_with_errors() {
        let ran = |finished, exit, stderr: &str| Ran {
            finished,
            exit,
            stdout: String::new(),
            stderr: stderr.to_string(),
        };
        assert_eq!(ended_well(&ran(true, 0, "")), Ok(()));
        assert_eq!(ended_well(&ran(true, 1, "error[E300]: type mismatch")), Ok(()));
        assert_eq!(ended_well(&ran(false, -1, "")), Err("timeout"));
        assert_eq!(ended_well(&ran(true, 101, "thread 'main' panicked at x")), Err("panic"));
    }

    #[test]
    fn ways_are_named_as_parity_names_them() {
        assert_eq!(Way::parse_list("vm, llvm_opt"), Ok(vec![Way::Vm, Way::LlvmOpt]));
        assert_eq!(Way::parse_list(DEFAULT_WAYS).map(|ways| ways.len()), Ok(4));
        assert!(Way::parse_list("vm_strict").is_err());
    }
}
