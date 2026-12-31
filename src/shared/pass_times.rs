//! How long each compiler pass takes, for `--pass-times`.
//!
//! [`time`] and [`start`] measure one pass. What runs inside a pass is
//! recorded under it, and a pass that runs again, once per function for
//! example, adds to the row it already has.
//!
//! Modules compile in parallel, so their times can't be added to the time the
//! user waited. [`start_module`] keeps them apart: a [`Report`] has the steps
//! of the whole run, which add up to its total, and for each [`Stage`] the
//! passes of all its modules, which can add up to more.
//!
//! Times are elapsed times on one thread, not CPU times, because the CPU time
//! of the process would mix the modules, and because waiting for the disk or
//! for `clang` is part of what the user waits for.
//!
//! Without the flag, a pass costs one read of [`is_active`].

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// When `--pass-times` was read, if it was given.
static STARTED: OnceLock<Instant> = OnceLock::new();
static COLLECTED: Mutex<Collected> = Mutex::new(Collected::new());
static FINISHED: OnceLock<Report> = OnceLock::new();

thread_local! {
    /// What is running on this thread, outermost first.
    static OPEN: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
}

/// A pass, or the time of a pass that no other row under it claims.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: &'static str,
    pub time: Duration,
    pub runs: u64,
    pub inner: Vec<Row>,
}

/// The modules that went through one stage of a build, such as checking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    pub name: &'static str,
    /// Each module's time, slowest first.
    pub modules: Vec<(PathBuf, Duration)>,
    /// The passes of all the modules, added up.
    pub passes: Vec<Row>,
}

/// Everything timed before the program started, slowest first at each level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub total: Duration,
    /// What the run did one after the other: these add up to `total`.
    pub steps: Vec<Row>,
    pub stages: Vec<Stage>,
}

struct Collected {
    steps: Vec<Row>,
    stages: Vec<StageSoFar>,
}

struct StageSoFar {
    name: &'static str,
    modules: BTreeMap<PathBuf, Duration>,
    passes: Vec<Row>,
}

struct Open {
    name: &'static str,
    /// Set for the work of one module, whose `name` is its stage.
    module: Option<PathBuf>,
    since: Instant,
    inner: Vec<Row>,
}

/// Turns the timing on when `--pass-times` is given.
pub fn configure(cli: bool) {
    if cli {
        STARTED.get_or_init(Instant::now);
    }
}

/// Whether passes are being timed.
pub fn is_active() -> bool {
    #[cfg(test)]
    if tests::RECORDING.with(|recording| recording.borrow().is_some()) {
        return true;
    }
    STARTED.get().is_some()
}

/// Ends the row that [`start`] began, also on an early return or a panic.
#[must_use = "the pass is timed until this is dropped"]
pub struct Timer {
    active: bool,
    /// The row is on the thread that began it, so a timer can't move away.
    _not_send: std::marker::PhantomData<*const ()>,
}

impl Drop for Timer {
    fn drop(&mut self) {
        if self.active {
            end();
        }
    }
}

/// Times `pass` until the returned timer is dropped.
#[inline]
pub fn start(pass: &'static str) -> Timer {
    begin(pass, None)
}

/// Times `run` as `pass`.
#[inline]
pub fn time<R>(pass: &'static str, run: impl FnOnce() -> R) -> R {
    let _timer = start(pass);
    run()
}

/// Times one module's work in `stage`, until the returned timer is dropped.
/// What it covers goes to the stage, not to the step running around it.
#[inline]
pub fn start_module(stage: &'static str, path: &Path) -> Timer {
    begin(stage, Some(path))
}

#[inline]
fn begin(name: &'static str, module: Option<&Path>) -> Timer {
    let active = is_active();
    if active {
        let module = module.map(Path::to_path_buf);
        OPEN.with(|open| {
            open.borrow_mut().push(Open { name, module, since: Instant::now(), inner: Vec::new() });
        });
    }
    Timer { active, _not_send: std::marker::PhantomData }
}

fn end() {
    let ended = OPEN.with(|open| {
        let mut open = open.borrow_mut();
        let done = open.pop()?;
        let time = done.since.elapsed();
        if done.module.is_some() {
            return Some((done, time));
        }
        match open.last_mut() {
            Some(around) => {
                add(&mut around.inner, done.into_row(time));
                None
            }
            None => Some((done, time)),
        }
    });
    if let Some((done, time)) = ended {
        with_collected(|collected| collected.record(done, time));
    }
}

impl Open {
    fn into_row(self, time: Duration) -> Row {
        Row { name: self.name, time, runs: 1, inner: self.inner }
    }
}

/// Adds `row` to the row of the same name in `rows`, or puts it there.
fn add(rows: &mut Vec<Row>, row: Row) {
    match rows.iter_mut().find(|there| there.name == row.name) {
        Some(there) => {
            there.time += row.time;
            there.runs += row.runs;
            for inner in row.inner {
                add(&mut there.inner, inner);
            }
        }
        None => rows.push(row),
    }
}

impl Collected {
    const fn new() -> Self {
        Self { steps: Vec::new(), stages: Vec::new() }
    }

    fn record(&mut self, mut done: Open, time: Duration) {
        let Some(path) = done.module.take() else {
            add(&mut self.steps, done.into_row(time));
            return;
        };
        let index =
            self.stages.iter().position(|stage| stage.name == done.name).unwrap_or_else(|| {
                self.stages.push(StageSoFar {
                    name: done.name,
                    modules: BTreeMap::new(),
                    passes: Vec::new(),
                });
                self.stages.len() - 1
            });
        let stage = &mut self.stages[index];
        *stage.modules.entry(path).or_default() += time;
        for row in done.inner {
            add(&mut stage.passes, row);
        }
    }

    fn report(&self, total: Duration) -> Report {
        let mut steps = self.steps.clone();
        finish_rows(&mut steps, total);
        let stages = self
            .stages
            .iter()
            .map(|stage| {
                let mut modules: Vec<_> =
                    stage.modules.iter().map(|(path, time)| (path.clone(), *time)).collect();
                modules.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
                let mut passes = stage.passes.clone();
                finish_rows(&mut passes, modules.iter().map(|(_, time)| *time).sum());
                Stage { name: stage.name, modules, passes }
            })
            .collect();
        Report { total, steps, stages }
    }
}

/// Sorts `rows`, slowest first, and adds `other`: the part of `whole` that
/// none of them claims.
fn finish_rows(rows: &mut Vec<Row>, whole: Duration) {
    if rows.is_empty() {
        return;
    }
    for row in rows.iter_mut() {
        finish_rows(&mut row.inner, row.time);
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.time));
    let claimed = rows.iter().map(|row| row.time).sum();
    let other = whole.saturating_sub(claimed);
    rows.push(Row { name: "other", time: other, runs: 1, inner: Vec::new() });
}

fn with_collected<R>(run: impl FnOnce(&mut Collected) -> R) -> R {
    #[cfg(test)]
    if let Some(recording) = tests::RECORDING.with(|recording| recording.borrow().clone()) {
        return run(&mut recording.lock().unwrap_or_else(|e| e.into_inner()));
    }
    run(&mut COLLECTED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Ends the timing and returns the report, the first time only: whichever way
/// a run ends, it is printed once.
pub fn finish() -> Option<&'static Report> {
    let total = STARTED.get()?.elapsed();
    let mut first = false;
    let report = FINISHED.get_or_init(|| {
        first = true;
        with_collected(|collected| collected.report(total))
    });
    first.then_some(report)
}

/// The report, once [`finish`] has made it.
pub fn finished() -> Option<&'static Report> {
    FINISHED.get()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    thread_local! {
        /// Where this test records, so that tests running in parallel don't
        /// see each other's passes.
        pub(super) static RECORDING: RefCell<Option<Arc<Mutex<Collected>>>> =
            const { RefCell::new(None) };
    }

    fn recording_to<R>(recording: &Arc<Mutex<Collected>>, run: impl FnOnce() -> R) -> R {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                RECORDING.with(|slot| slot.borrow_mut().take());
            }
        }
        RECORDING.with(|slot| *slot.borrow_mut() = Some(recording.clone()));
        let _reset = Reset;
        run()
    }

    /// The report of what `run` times, as if the whole took `total`.
    fn recorded(total: Duration, run: impl FnOnce()) -> Report {
        let recording = Arc::new(Mutex::new(Collected::new()));
        recording_to(&recording, run);
        let collected = recording.lock().unwrap();
        collected.report(total)
    }

    const LONG: Duration = Duration::from_secs(3600);

    fn row<'a>(rows: &'a [Row], name: &str) -> &'a Row {
        rows.iter().find(|row| row.name == name).unwrap_or_else(|| panic!("no {name} in {rows:?}"))
    }

    fn sum(rows: &[Row]) -> Duration {
        rows.iter().map(|row| row.time).sum()
    }

    #[test]
    fn a_pass_inside_another_is_recorded_under_it() {
        let report = recorded(LONG, || {
            time("core", || time("beta_reduce", || std::thread::sleep(Duration::from_millis(2))))
        });
        let core = row(&report.steps, "core");
        assert!(core.time >= row(&core.inner, "beta_reduce").time);
        assert!(report.steps.iter().all(|step| step.name != "beta_reduce"));
    }

    #[test]
    fn a_pass_that_runs_again_adds_to_its_row() {
        let report = recorded(LONG, || {
            for _ in 0..3 {
                time("core", || time("beta_reduce", || ()));
            }
        });
        let core = row(&report.steps, "core");
        assert_eq!((core.runs, row(&core.inner, "beta_reduce").runs), (3, 3));
    }

    #[test]
    fn the_rows_add_up_to_what_is_around_them() {
        let report = recorded(LONG, || {
            time("core", || time("beta_reduce", || ()));
            time("link", || ());
        });
        assert_eq!(sum(&report.steps), LONG);
        let core = row(&report.steps, "core");
        assert_eq!(sum(&core.inner), core.time);
    }

    #[test]
    fn the_slowest_row_is_first() {
        let report = recorded(LONG, || {
            time("fast", || ());
            time("slow", || std::thread::sleep(Duration::from_millis(5)));
        });
        assert_eq!(report.steps[0].name, "slow");
    }

    #[test]
    fn a_modules_passes_are_kept_apart_from_the_step_around_them() {
        let report = recorded(LONG, || {
            time("compile modules", || {
                let _module = start_module("compile", Path::new("a.flx"));
                time("infer", || ());
            })
        });
        assert!(row(&report.steps, "compile modules").inner.is_empty());
        assert_eq!(report.stages[0].name, "compile");
        assert_eq!(report.stages[0].modules[0].0, Path::new("a.flx"));
        assert_eq!(row(&report.stages[0].passes, "infer").runs, 1);
    }

    #[test]
    fn modules_on_two_threads_are_added_up() {
        let recording = Arc::new(Mutex::new(Collected::new()));
        std::thread::scope(|scope| {
            for path in ["a.flx", "b.flx"] {
                let recording = &recording;
                scope.spawn(move || {
                    recording_to(recording, || {
                        let _module = start_module("compile", Path::new(path));
                        time("infer", || ());
                    })
                });
            }
        });
        let report = recording.lock().unwrap().report(LONG);
        assert_eq!(report.stages.len(), 1);
        assert_eq!(report.stages[0].modules.len(), 2);
        assert_eq!(row(&report.stages[0].passes, "infer").runs, 2);
    }

    #[test]
    fn a_module_seen_twice_in_a_stage_is_listed_once() {
        let report = recorded(LONG, || {
            for _ in 0..2 {
                let _module = start_module("compile", Path::new("a.flx"));
            }
        });
        assert_eq!(report.stages[0].modules.len(), 1);
    }

    #[test]
    fn a_pass_that_returns_early_or_panics_still_ends() {
        fn fails() -> Result<(), ()> {
            let _timer = start("fails");
            Err(())?;
            Ok(())
        }
        let report = recorded(LONG, || {
            assert!(fails().is_err());
            let panicked = std::panic::catch_unwind(|| time("panics", || panic!("expected")));
            assert!(panicked.is_err());
            time("after", || ());
        });
        for name in ["fails", "panics", "after"] {
            assert_eq!(row(&report.steps, name).runs, 1);
        }
    }

    #[test]
    fn nothing_is_recorded_without_the_flag() {
        assert_eq!(time("infer", || 42), 42);
        assert!(OPEN.with(|open| open.borrow().is_empty()));
        assert!(!is_active());
    }
}
