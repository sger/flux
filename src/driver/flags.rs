use std::path::PathBuf;

use crate::driver::{
    backend::Backend,
    backend_policy,
    mode::{AetherDumpMode, CoreDumpMode, DiagnosticOutputFormat, RunGoal},
};

/// Backend-selection and backend-output switches for a driver invocation.
#[derive(Debug, Clone)]
pub struct DriverBackendFlags {
    pub selected: Backend,
    pub use_llvm: bool,
    pub emit_llvm: bool,
    pub emit_binary: bool,
    /// Link the debug-heap runtime, which catches a use after free
    /// (0188 S10c). Native only.
    pub debug_heap: bool,
    /// Report the blocks still live when the program ends, on the debug
    /// heap (0190 S15). Implies `debug_heap`.
    pub leak_check: bool,
    pub output_path: Option<String>,
    /// Where a package's native program goes, `target/bin/<profile>/<name>`.
    /// Only an uncached run or `output_path` puts it elsewhere.
    pub program_path: Option<PathBuf>,
}

/// Input-path and module-root options for a driver invocation.
#[derive(Debug, Clone)]
pub struct DriverInputFlags {
    pub input_path: Option<String>,
    pub roots: Vec<PathBuf>,
    pub roots_only: bool,
    pub test_filter: Option<String>,
}

/// `--record <tape>` or `--replay <tape>` (proposal 0188 S1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TapeRequest {
    Record(PathBuf),
    Replay(PathBuf),
}

/// Runtime-only execution controls that do not affect frontend semantics.
#[derive(Debug, Clone)]
pub struct DriverRuntimeFlags {
    pub verbose: bool,
    pub leak_detector: bool,
    pub trace: bool,
    pub trace_aether: bool,
    pub show_stats: bool,
    /// `--pass-times`: print how long each compiler pass took.
    pub pass_times: bool,
    pub profiling: bool,
    /// Suppress per-module compile-progress lines (`[n of m] Compiling …`).
    /// Set by surfaces that recompile on every interaction (the REPL), where the
    /// progress chatter is noise rather than feedback.
    pub quiet: bool,
    /// Whether to run the program, or stop once it is built or checked.
    pub goal: RunGoal,
    /// Record the run's effects to a tape, or replay them from one.
    pub tape: Option<TapeRequest>,
    /// `--metrics <file>` (hidden): write counts that are the same on every
    /// run, one `key<TAB>value` per line (0190 §15; §12 adds more).
    pub metrics_path: Option<PathBuf>,
    /// `--stats-json <file>` (hidden): write `--stats`' timings, one record
    /// per phase, as JSON, so a tool can compare two builds.
    pub stats_json_path: Option<PathBuf>,
    /// Run under the debugger (`flux debug`, proposal 0188 S2).
    pub debugger: Option<DebuggerRequest>,
}

/// How `flux debug` takes its commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebuggerRequest {
    /// Read commands from this file instead of stdin.
    pub script: Option<PathBuf>,
    /// Serve a debug adapter (`flux-dap`) at this address instead of
    /// reading commands (0188 S4).
    pub engine: Option<String>,
}

/// Dump and inspection surfaces emitted by the driver.
#[derive(Debug, Clone)]
pub struct DriverDumpFlags {
    pub dump_repr: bool,
    pub dump_cfg: bool,
    pub dump_core: CoreDumpMode,
    pub dump_aether: AetherDumpMode,
    pub dump_lir: bool,
    pub dump_lir_llvm: bool,
    /// Print each module's debug information (proposal 0188) and stop.
    pub dump_debug_info: bool,
}

/// Diagnostic rendering and reporting options shared across driver modes.
#[derive(Debug, Clone)]
pub struct DriverDiagnosticFlags {
    pub max_errors: usize,
    pub diagnostics_format: DiagnosticOutputFormat,
    pub all_errors: bool,
}

/// Cache configuration for compiler artifacts and reusable outputs.
#[derive(Debug, Clone)]
pub struct DriverCacheFlags {
    pub cache_dir: Option<PathBuf>,
    pub no_cache: bool,
    /// Forbid network access while resolving dependencies. Backs `--offline`.
    pub offline: bool,
    /// Make any change to `flux.lock` an error. Backs `--locked`.
    pub locked: bool,
    /// Also remove downloaded git dependencies. Backs `flux clean --deps`.
    /// Separate from the build cache because refetching costs the network,
    /// while recompiling costs only CPU — so the two are worth clearing on
    /// different occasions.
    pub clean_deps: bool,
    /// Remove the global content-addressed build-artifact store.
    pub clean_store: bool,
}

/// Frontend/lowering semantic knobs that affect compilation behavior.
#[derive(Debug, Clone)]
pub struct DriverLanguageFlags {
    pub enable_optimize: bool,
    pub enable_analyze: bool,
    pub strict_mode: bool,
    /// How much debug information to produce (`-g` / `--debug`).
    pub debug_level: crate::debuginfo::DebugLevel,
    /// Optimize the program across its modules and the runtime when it is
    /// linked (`--lto`). Native only.
    pub lto: bool,
}

/// The selected package build profile and the parse-time overrides that must
/// remain available until the package manifest has been resolved.
#[derive(Debug, Clone, Default)]
pub struct DriverProfileFlags {
    pub name: Option<String>,
    pub resolved: Option<Profile>,
    pub cli_use_llvm: Option<bool>,
    pub cli_optimize: Option<bool>,
    pub cli_debug: Option<crate::debuginfo::DebugLevel>,
    pub cli_lto: Option<bool>,
}

/// Concrete settings returned by the Flume profile resolver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profile {
    pub backend: Backend,
    pub optimize: bool,
    pub debug: bool,
    pub lto: bool,
}

/// All per-invocation driver options, grouped by concern.
///
/// This keeps command parsing explicit while avoiding a single flat "bag of flags"
/// passed through every driver subsystem.
#[derive(Debug, Clone)]
pub struct DriverFlags {
    pub backend: DriverBackendFlags,
    pub input: DriverInputFlags,
    pub runtime: DriverRuntimeFlags,
    pub dumps: DriverDumpFlags,
    pub diagnostics: DriverDiagnosticFlags,
    pub cache: DriverCacheFlags,
    pub language: DriverLanguageFlags,
    pub profile: DriverProfileFlags,
}

impl DriverFlags {
    /// Recomputes the effective backend from the backend-related switches.
    pub fn finalize_backend(mut self) -> Self {
        self.backend.selected = Backend::select(&self);
        self
    }

    /// Returns true when the invocation should run through the native backend.
    pub fn is_native_backend(&self) -> bool {
        self.backend.selected == Backend::Native
    }

    /// Returns true when any dump/report surface disables normal VM-cache reuse.
    pub fn has_dump_requests(&self) -> bool {
        backend_policy::has_dump_requests(self)
    }

    /// Returns true when VM bytecode cache reuse is allowed for this invocation.
    pub fn allow_vm_cache(&self) -> bool {
        backend_policy::allow_vm_cache(self)
    }
}

#[cfg(test)]
mod tests {
    use super::DriverFlags;
    use crate::driver::{backend::Backend, test_support::base_flags};

    fn finalized(mut flags: DriverFlags) -> DriverFlags {
        flags = flags.finalize_backend();
        flags
    }

    #[test]
    fn finalize_backend_keeps_vm_when_native_switches_are_absent() {
        let flags = finalized(base_flags());

        assert_eq!(flags.backend.selected, Backend::Vm);
        assert!(!flags.is_native_backend());
    }

    #[test]
    fn finalize_backend_selects_native_for_llvm() {
        let mut flags = base_flags();
        flags.backend.use_llvm = true;

        let flags = finalized(flags);

        assert_eq!(flags.backend.selected, Backend::Native);
        assert!(flags.is_native_backend());
    }

    #[test]
    fn finalize_backend_selects_native_for_emit_llvm() {
        let mut flags = base_flags();
        flags.backend.emit_llvm = true;

        let flags = finalized(flags);

        assert_eq!(flags.backend.selected, Backend::Native);
        assert!(flags.is_native_backend());
    }

    #[test]
    fn finalize_backend_selects_native_for_emit_binary() {
        let mut flags = base_flags();
        flags.backend.emit_binary = true;

        let flags = finalized(flags);

        assert_eq!(flags.backend.selected, Backend::Native);
        assert!(flags.is_native_backend());
    }
}
