//! What a build shows on stderr while it works.
//!
//! On a terminal:
//!
//! ```text
//! [17 of 18] Compiling  App.Util   [source changed]
//! [18 of 18] Compiling  main       [App.Util changed]
//!  ⠹ [codegen ] [████████████░░░░] 14/18   0.9s        <- live, then erased
//!      Linking target/bin/release/app
//!     Finished `release` profile [native, optimized] in 1.42s (2 compiled, 16 cached)
//!      Running target/bin/release/app
//! ```
//!
//! Anywhere else (a pipe, a file, an editor) it is one plain line per module
//! and a line naming the backend. Snapshots, the parity checker and the debug
//! adapter read those, so they must not change with the display.
//!
//! The build is one per process and it can stop at many places, so its state is
//! kept here and not passed around. Everything that prints during a build
//! either goes through this module or calls [`hide`] first, or it would land on
//! top of the live line.

use std::{
    collections::HashMap,
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::driver::{
    backend_policy::vm_run_banner, flags::DriverFlags, support::shared::progress_line,
};

/// Braille frames, which animate in place without changing width.
const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// How often the live line is drawn. Fast enough to read as motion, slow enough
/// that a long build is not thousands of writes to a terminal.
const TICK: Duration = Duration::from_millis(80);

/// A build that is done sooner shows no live line, so a cached run doesn't
/// flicker.
const DELAY: Duration = Duration::from_millis(100);

const BAR_WIDTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Output {
    Quiet,
    Plain,
    Terminal,
}

/// The part of the build the live line names.
#[cfg_attr(not(feature = "llvm"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    Resolve,
    Fetch,
    Check,
    Compile,
    Codegen,
    Link,
    Test,
}

impl Phase {
    fn label(self) -> &'static str {
        match self {
            Self::Resolve => "resolve",
            Self::Fetch => "fetch",
            Self::Check => "check",
            Self::Compile => "compile",
            Self::Codegen => "codegen",
            Self::Link => "link",
            Self::Test => "test",
        }
    }
}

struct Build {
    output: Output,
    verbose: bool,
    started: Option<Instant>,
    /// "`release` profile [native, optimized]"
    summary: String,
    compiled: usize,
    cached: usize,
    /// Why the check of a module started over. A native build checks every
    /// module before it generates code, and only then says it compiled it.
    reasons: Option<HashMap<PathBuf, String>>,
    phase: Phase,
    done: usize,
    total: usize,
    /// Something else is printing; the next phase or module shows the line again.
    hidden: bool,
    drawn: bool,
    frame: usize,
    ticker: Option<Ticker>,
}

struct Ticker {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

static BUILD: Mutex<Build> = Mutex::new(Build {
    output: Output::Plain,
    verbose: false,
    started: None,
    summary: String::new(),
    compiled: 0,
    cached: 0,
    reasons: None,
    phase: Phase::Resolve,
    done: 0,
    total: 0,
    hidden: false,
    drawn: false,
    frame: 0,
    ticker: None,
});

fn build() -> MutexGuard<'static, Build> {
    // The state only decides what is shown, so it is still good after a panic.
    BUILD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Build {
    /// Removes the live line, so that the next write starts on a clean one.
    fn erase(&mut self) {
        if std::mem::take(&mut self.drawn) {
            eprint!("\r\x1b[K");
        }
    }

    fn draw(&mut self) {
        let Some(started) = self.started else { return };
        if self.ticker.is_none() || self.hidden || started.elapsed() < DELAY {
            return;
        }
        let line = live_line(self.frame, self.phase, self.done, self.total, started.elapsed());
        let mut stderr = std::io::stderr().lock();
        let _ = write!(stderr, "\r\x1b[K{line}");
        let _ = stderr.flush();
        self.drawn = true;
    }

    /// Prints `line` above the live line.
    fn print(&mut self, line: &str) {
        self.erase();
        eprintln!("{line}");
        self.draw();
    }

    fn set_phase(&mut self, phase: Phase, total: usize) {
        (self.phase, self.done, self.total, self.hidden) = (phase, 0, total, false);
    }
}

/// Starts showing a build. A package command starts one before it reads the
/// manifest and again when it knows the settings; only the first starts the
/// clock and the live line.
pub(crate) fn start(flags: &DriverFlags) {
    let terminal = std::io::stderr().is_terminal();
    let mut build = build();
    build.output = match (flags.runtime.quiet, terminal) {
        (true, _) => Output::Quiet,
        (false, true) => Output::Terminal,
        (false, false) => Output::Plain,
    };
    build.verbose = flags.runtime.verbose;
    build.summary = summary(flags);
    if build.started.is_some() {
        return;
    }
    build.started = Some(Instant::now());
    if build.output == Output::Terminal && !build.verbose && live_line_allowed(terminal) {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = thread::spawn(move || tick(&stopped));
        build.ticker = Some(Ticker { stop, thread });
    }
}

/// Shows nothing from here on, for a surface that compiles on every keystroke.
pub(crate) fn silence() {
    build().output = Output::Quiet;
}

fn tick(stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        {
            let mut build = build();
            build.frame += 1;
            build.draw();
        }
        sleep_until_stopped(TICK, stop);
    }
}

/// Whether a live line would be seen by a person, on a terminal that can erase
/// it. `NO_COLOR` asks for plain output, which a line that redraws itself isn't.
fn live_line_allowed(terminal: bool) -> bool {
    allowed_by(terminal, |name| std::env::var(name).ok())
}

fn allowed_by(terminal: bool, var: impl Fn(&str) -> Option<String>) -> bool {
    terminal && var("NO_COLOR").is_none() && var("TERM").as_deref() != Some("dumb")
}

/// Names the phase in the live line, with `total` steps to count, or none.
pub(crate) fn phase(phase: Phase, total: usize) {
    build().set_phase(phase, total);
}

/// Counts one step of the phase. Called from the threads that do the work, so
/// the line moves while a batch is still running.
pub(crate) fn step() {
    build().done += 1;
}

/// A module that was compiled, or taken from the cache.
pub(crate) struct Module<'a> {
    pub(crate) number: usize,
    pub(crate) total: usize,
    pub(crate) path: &'a Path,
    pub(crate) name: &'a str,
    /// The name its source declares, where `name` is only the file's: piped
    /// output keeps the file's name.
    pub(crate) declared: Option<&'a str>,
    pub(crate) cached: bool,
    /// Why the cache didn't have it.
    pub(crate) miss: Option<&'a str>,
    /// The dependency that changed and made it start over.
    pub(crate) changed: Option<&'a str>,
}

/// Reports a module of the phase that produces code.
pub(crate) fn module(module: &Module<'_>, plain_action: &str) {
    let mut build = build();
    if module.cached {
        build.cached += 1;
    } else {
        build.compiled += 1;
    }
    match build.output {
        Output::Quiet => {}
        Output::Plain => {
            if build.verbose
                && !module.cached
                && let Some(miss) = module.miss
            {
                eprintln!("  cache miss ({}): {miss}", module.name);
            }
            let action = if module.cached { "Cached" } else { plain_action };
            eprintln!("{}", progress_line(module.number, module.total, action, module.name));
        }
        Output::Terminal if module.cached && !build.verbose => {}
        Output::Terminal => {
            let action = if module.cached { "Cached" } else { "Compiling" };
            let checked = build.reasons.as_ref().and_then(|reasons| reasons.get(module.path));
            let changed = module.changed.map(|name| format!("{name} changed"));
            // An object is stored under its source's hash, so after an edit it
            // is only "not found", and the check knows that the source changed.
            let reason = changed
                .or_else(|| module.miss.and_then(why))
                .or_else(|| checked.and_then(|miss| why(miss)));
            let line = module_line(module, action, reason.as_deref().filter(|_| !module.cached));
            build.hidden = false;
            build.print(&line);
        }
    }
}

/// Reports a module that was only checked: a native build compiles it later.
pub(crate) fn checked_module(number: usize, total: usize, name: &str, cached: bool) {
    let build = build();
    if build.output == Output::Plain {
        let action = if cached { "Cached" } else { "Compiling" };
        eprintln!("{}", progress_line(number, total, action, name));
    }
}

/// Keeps the reason `path` is checked again, for when it is compiled.
pub(crate) fn remember_reason(path: &Path, reason: String) {
    build().reasons.get_or_insert_default().insert(path.to_path_buf(), reason);
}

/// Prints a line that is about the compiler's own steps. A terminal shows it
/// only when asked for detail.
pub(crate) fn detail(line: &str) {
    let mut build = build();
    match build.output {
        Output::Quiet => {}
        Output::Terminal if !build.verbose => {}
        _ => build.print(line),
    }
}

/// Prints a line of progress that isn't about a module.
pub(crate) fn note(line: &str) {
    let mut build = build();
    if build.output != Output::Quiet {
        build.print(line);
    }
}

/// Prints an error in place of the live line.
pub(crate) fn error(line: &str) {
    hide();
    eprintln!("{line}");
}

/// Erases the live line until the build moves on. Everything that prints during
/// a build without this module calls it first.
pub(crate) fn hide() {
    let mut build = build();
    build.erase();
    build.hidden = true;
}

/// Says that `program` is being linked.
#[cfg_attr(not(feature = "llvm"), allow(dead_code))]
pub(crate) fn linking(program: &Path) {
    let mut build = build();
    build.set_phase(Phase::Link, 0);
    if build.output == Output::Terminal {
        let line = status_line("Linking", &shown_path(program));
        build.print(&line);
    }
}

/// Names the program a build wrote. A script reads it from stdout; a person has
/// just seen it on the `Linking` line.
#[cfg_attr(not(feature = "llvm"), allow(dead_code))]
pub(crate) fn wrote(program: &Path) {
    let output = build().output;
    if output == Output::Plain || (output == Output::Terminal && !std::io::stdout().is_terminal()) {
        println!("Emitted binary: {}", program.display());
    }
}

/// Ends the live line for good and says what was built, and how long it took.
pub(crate) fn finish() {
    let ticker = build().ticker.take();
    if let Some(Ticker { stop, thread }) = ticker {
        stop.store(true, Ordering::Relaxed);
        let _ = thread.join();
    }
    let mut build = build();
    build.erase();
    if let (Output::Terminal, Some(started)) = (build.output, build.started) {
        let text = finished_text(&build.summary, started.elapsed(), build.compiled, build.cached);
        eprintln!("{}", status_line("Finished", &text));
    }
}

/// Says that the program built from `path` starts.
pub(crate) fn running(path: &Path) {
    if build().output == Output::Terminal {
        eprintln!("{}", status_line("Running", &shown_path(path)));
    }
}

/// Ends the build of a program that the VM runs.
pub(crate) fn run_on_vm(path: &str) {
    detail(vm_run_banner());
    finish();
    running(Path::new(path));
}

/// "`release` profile [native, optimized]"; a loose file has no profile.
fn summary(flags: &DriverFlags) -> String {
    let mut settings = vec![
        if flags.is_native_backend() { "native" } else { "vm" },
        if flags.language.enable_optimize { "optimized" } else { "unoptimized" },
    ];
    if flags.language.debug_level.is_enabled() {
        settings.push("debug");
    }
    if flags.language.lto && flags.is_native_backend() {
        settings.push("lto");
    }
    let settings = format!("[{}]", settings.join(", "));
    match flags.profile.resolved {
        Some(_) => {
            let name = flags.profile.name.as_deref().unwrap_or("dev");
            format!("`{name}` profile {settings}")
        }
        None => settings,
    }
}

fn finished_text(summary: &str, took: Duration, compiled: usize, cached: usize) -> String {
    let mut text = format!("{summary} in {:.2}s", took.as_secs_f64());
    if compiled > 0 {
        text.push_str(&format!(" ({compiled} compiled, {cached} cached)"));
    }
    text
}

fn live_line(frame: usize, phase: Phase, done: usize, total: usize, elapsed: Duration) -> String {
    let frame = FRAMES[frame % FRAMES.len()];
    let seconds = elapsed.as_secs_f64();
    let label = phase.label();
    if total == 0 {
        return format!(" {frame} [{label:<8}] {seconds:>5.1}s");
    }
    let done = done.min(total);
    let filled = done * BAR_WIDTH / total;
    let bar = "█".repeat(filled) + &"░".repeat(BAR_WIDTH - filled);
    format!(" {frame} [{label:<8}] [{bar}] {done}/{total} {seconds:>5.1}s")
}

fn module_line(module: &Module<'_>, action: &str, reason: Option<&str>) -> String {
    let name = module.declared.unwrap_or(module.name);
    match reason {
        Some(reason) => {
            let name = format!("{name:<10}");
            format!("{} [{reason}]", progress_line(module.number, module.total, action, &name))
        }
        None => progress_line(module.number, module.total, action, name),
    }
}

/// The short form of a cache's miss reason. A module that was never built has
/// none.
fn why(miss: &str) -> Option<String> {
    if let Some(dependency) = miss.strip_prefix("dependency mismatch (") {
        let (name, label) = dependency.split_once("): ")?;
        // The VM's cache gives the file, the others `Module @ file`.
        let name = match name.split_once(" @ ") {
            Some((module, _)) => module.into(),
            None => Path::new(name).file_stem()?.to_string_lossy(),
        };
        return label.contains("fingerprint").then(|| format!("{name} changed"));
    }
    let short = match miss {
        "source hash mismatch" => "source changed",
        "semantic config mismatch" => "settings changed",
        "compiler version mismatch" | "format version mismatch" => "compiler changed",
        "corrupt payload" | "bad magic" | "invalid json" | "invalid metadata" => "cache damaged",
        _ => return None,
    };
    Some(short.to_string())
}

/// A line of the build as a whole: the verb is right-aligned, so the lines stand
/// apart from the modules above them.
fn status_line(verb: &str, text: &str) -> String {
    if std::env::var_os("NO_COLOR").is_some() {
        format!("{verb:>12} {text}")
    } else {
        format!("\x1b[1;32m{verb:>12}\x1b[0m {text}")
    }
}

/// `path` as the user would type it from here.
fn shown_path(path: &Path) -> String {
    let here = std::env::current_dir().unwrap_or_default();
    path.strip_prefix(here).unwrap_or(path).display().to_string()
}

/// A line that moves while something of unknown length runs, such as a
/// download: it shows that the build is waiting and not stuck. During a build it
/// is the build's own live line.
pub(crate) struct Spinner {
    ticker: Option<Ticker>,
}

impl Spinner {
    pub(crate) fn start(message: &str) -> Self {
        {
            let mut build = build();
            if build.ticker.is_some() {
                build.set_phase(Phase::Fetch, 0);
                return Self { ticker: None };
            }
            if build.output == Output::Quiet {
                return Self { ticker: None };
            }
        }
        if !live_line_allowed(std::io::stderr().is_terminal()) {
            return Self { ticker: None };
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let message = message.to_string();
        let thread = thread::spawn(move || spin(&message, &stopped));
        Self { ticker: Some(Ticker { stop, thread }) }
    }
}

impl Drop for Spinner {
    /// Waits for the thread, so the next write can't meet a half-drawn line.
    fn drop(&mut self) {
        if let Some(Ticker { stop, thread }) = self.ticker.take() {
            stop.store(true, Ordering::Relaxed);
            let _ = thread.join();
        }
    }
}

fn spin(message: &str, stop: &AtomicBool) {
    let mut frame = 0;
    while !stop.load(Ordering::Relaxed) {
        eprint!("\r\x1b[K  {} {message}", FRAMES[frame % FRAMES.len()]);
        let _ = std::io::stderr().flush();
        frame += 1;
        sleep_until_stopped(TICK, stop);
    }
    eprint!("\r\x1b[K");
    let _ = std::io::stderr().flush();
}

/// Sleeps in slices, so that work which ends just after a redraw isn't held up
/// for the rest of the tick.
fn sleep_until_stopped(total: Duration, stop: &AtomicBool) {
    const SLICE: Duration = Duration::from_millis(10);
    let mut slept = Duration::ZERO;
    while slept < total && !stop.load(Ordering::Relaxed) {
        thread::sleep(SLICE);
        slept += SLICE;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::{backend::Backend, flags::Profile, test_support::base_flags};

    #[test]
    fn a_live_line_needs_a_terminal_that_wants_one() {
        let with = |name: &'static str, value: &'static str| {
            move |asked: &str| (asked == name).then(|| value.to_string())
        };
        assert!(allowed_by(true, with("TERM", "xterm-256color")));
        assert!(!allowed_by(false, with("TERM", "xterm-256color")));
        assert!(!allowed_by(true, with("TERM", "dumb")));
        assert!(!allowed_by(true, with("NO_COLOR", "1")));
    }

    #[test]
    fn the_live_line_fills_as_the_phase_advances() {
        let line =
            |done, total| live_line(2, Phase::Codegen, done, total, Duration::from_millis(900));
        assert_eq!(line(0, 18), " ⠹ [codegen ] [░░░░░░░░░░░░░░░░] 0/18   0.9s");
        assert_eq!(line(14, 18), " ⠹ [codegen ] [████████████░░░░] 14/18   0.9s");
        assert_eq!(line(19, 18), " ⠹ [codegen ] [████████████████] 18/18   0.9s");
        assert_eq!(line(0, 0), " ⠹ [codegen ]   0.9s");
    }

    #[test]
    fn a_compiled_module_says_why() {
        let module = Module {
            number: 7,
            total: 18,
            path: Path::new("src/App/Util.flx"),
            name: "Util",
            declared: Some("App.Util"),
            cached: false,
            miss: None,
            changed: None,
        };
        assert_eq!(
            module_line(&module, "Compiling", Some("source changed")),
            "[ 7 of 18] Compiling  App.Util   [source changed]"
        );
        assert_eq!(module_line(&module, "Compiling", None), "[ 7 of 18] Compiling  App.Util");
    }

    #[test]
    fn a_miss_reason_is_short_and_absent_on_a_first_build() {
        let why = |miss| why(miss);
        assert_eq!(why("not found"), None);
        assert_eq!(why("source hash mismatch").as_deref(), Some("source changed"));
        assert_eq!(why("semantic config mismatch").as_deref(), Some("settings changed"));
        assert_eq!(
            why("dependency mismatch (App.Util @ /p/src/App/Util.flx): interface fingerprint changed")
                .as_deref(),
            Some("App.Util changed")
        );
    }

    #[test]
    fn the_last_line_names_the_settings_and_the_work() {
        let mut flags = base_flags();
        assert_eq!(summary(&flags), "[vm, unoptimized]");
        flags.backend.selected = Backend::Native;
        flags.backend.use_llvm = true;
        flags.language.enable_optimize = true;
        flags.profile.name = Some("release".into());
        flags.profile.resolved =
            Some(Profile { backend: Backend::Native, optimize: true, debug: false, lto: false });
        let summary = summary(&flags);
        assert_eq!(summary, "`release` profile [native, optimized]");
        let took = Duration::from_millis(1420);
        assert_eq!(
            finished_text(&summary, took, 2, 16),
            "`release` profile [native, optimized] in 1.42s (2 compiled, 16 cached)"
        );
        assert_eq!(finished_text("[vm]", took, 0, 18), "[vm] in 1.42s");
    }
}
