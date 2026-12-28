//! IR checks after every pass (proposal 0190 §14), as rustc's
//! `-Zvalidate-mir` and Swift's `-sil-verify-all` do.
//!
//! With the hidden `--verify-each` (or `FLUX_VERIFY_EACH=1`), each IR's
//! checker runs after every pass rather than at a few points: Core lint after
//! each Core pass, Aether's contract after each Aether pass, `validate_ir`
//! after each CFG pass, and `lir::verify` after lowering and after each LIR
//! pass. A failure names the pass that ran last, so a broken pass is found
//! where it breaks the IR.
//! It is off by default, since it multiplies the cost of checking.

use std::sync::OnceLock;

static ENABLED: OnceLock<bool> = OnceLock::new();

#[cfg(test)]
thread_local! {
    /// This test thread's setting, which wins over the process's: unit tests
    /// run in parallel, and a test that checks what happens with the checks
    /// off must not depend on `FLUX_VERIFY_EACH` in its environment.
    static TEST_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Sets the switch from `--verify-each`, falling back to `FLUX_VERIFY_EACH`.
pub fn configure(cli: bool) {
    ENABLED.get_or_init(|| cli || env_enabled());
}

fn env_enabled() -> bool {
    std::env::var("FLUX_VERIFY_EACH").is_ok_and(|value| value.trim() == "1")
}

/// Whether each pass is followed by a check.
pub fn is_active() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_OVERRIDE.with(std::cell::Cell::get) {
        return on;
    }
    *ENABLED.get_or_init(env_enabled)
}

/// Runs `f` with the checks on, on this thread only.
#[cfg(test)]
pub(crate) fn with_enabled<R>(f: impl FnOnce() -> R) -> R {
    with_override(true, f)
}

/// Runs `f` with the checks off, on this thread only, whatever
/// `FLUX_VERIFY_EACH` says.
#[cfg(test)]
pub(crate) fn with_disabled<R>(f: impl FnOnce() -> R) -> R {
    with_override(false, f)
}

#[cfg(test)]
fn with_override<R>(on: bool, f: impl FnOnce() -> R) -> R {
    /// Puts back the setting `f` started with, even if `f` panics.
    struct Restore(Option<bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_OVERRIDE.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(TEST_OVERRIDE.with(|cell| cell.replace(Some(on))));
    f()
}
