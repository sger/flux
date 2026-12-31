//! Shared CLI parsing helpers used by the command-line entrypoint.
//!
//! This module keeps argument extraction allocation-light by mutating the argv buffer in place
//! and by grouping related flags into compact structs before they are converted into
//! `DriverFlags`.

use std::{path::PathBuf, str::FromStr};

use crate::{
    debuginfo::DebugLevel,
    diagnostics::DEFAULT_MAX_ERRORS,
    driver::{
        AetherDumpMode, CoreDumpMode,
        backend::Backend,
        flags::{
            DriverBackendFlags, DriverCacheFlags, DriverDiagnosticFlags, DriverDumpFlags,
            DriverFlags, DriverInputFlags, DriverLanguageFlags, DriverRuntimeFlags, TapeRequest,
        },
        mode::DiagnosticOutputFormat,
    },
};

/// Parsed backend-related CLI flags that affect backend selection or backend outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ParsedCliBackendFlags {
    pub(crate) use_llvm: Option<bool>,
    pub(crate) emit_llvm: bool,
    pub(crate) emit_binary: bool,
    /// `--debug-heap`: link the debug-heap runtime (0188 S10c).
    pub(crate) debug_heap: bool,
    /// `--leak-check`: the debug heap, reporting blocks live at exit
    /// (0190 S15).
    pub(crate) leak_check: bool,
}

/// Parsed runtime-related CLI flags that affect execution-time reporting or tracing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ParsedCliRuntimeFlags {
    pub(crate) verbose: bool,
    pub(crate) leak_detector: bool,
    pub(crate) trace: bool,
    pub(crate) trace_aether: bool,
    pub(crate) show_stats: bool,
    pub(crate) pass_times: bool,
    pub(crate) profiling: bool,
    /// Suppress `[n of m] Compiling …` lines. Set by `--quiet`, and by the
    /// manifest resolver's child invocation, whose compile progress describes
    /// the resolver rather than the user's build.
    pub(crate) quiet: bool,
}

/// Parsed language-related CLI flags that affect compilation semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ParsedCliLanguageFlags {
    pub(crate) enable_optimize: Option<bool>,
    pub(crate) lto: Option<bool>,
    pub(crate) enable_analyze: bool,
    pub(crate) strict_mode: bool,
}

/// Parsed dump-related CLI flags that select dump-only execution surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ParsedCliDumpFlags {
    pub(crate) dump_repr: bool,
    pub(crate) dump_cfg: bool,
    pub(crate) dump_aether: AetherDumpMode,
    pub(crate) dump_lir: bool,
    pub(crate) dump_lir_llvm: bool,
    pub(crate) dump_debug_info: bool,
}

impl Default for ParsedCliDumpFlags {
    /// Returns the dump flag set with every dump surface disabled.
    fn default() -> Self {
        Self {
            dump_repr: false,
            dump_cfg: false,
            dump_aether: AetherDumpMode::None,
            dump_lir: false,
            dump_lir_llvm: false,
            dump_debug_info: false,
        }
    }
}

/// Parsed execution-policy flags that do not fit the backend/runtime/language groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ParsedCliExecutionFlags {
    pub(crate) no_cache: bool,
    pub(crate) clean_deps: bool,
    pub(crate) clean_store: bool,
    pub(crate) offline: bool,
    pub(crate) locked: bool,
    pub(crate) roots_only: bool,
    pub(crate) test_mode: bool,
    pub(crate) all_errors: bool,
    /// Hidden: check each IR after every pass (0190 §14).
    pub(crate) verify_each: bool,
}

/// Grouped boolean and mode-like CLI flags extracted from argv.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ParsedCliFlags {
    pub(crate) backend: ParsedCliBackendFlags,
    pub(crate) runtime: ParsedCliRuntimeFlags,
    pub(crate) language: ParsedCliLanguageFlags,
    pub(crate) dumps: ParsedCliDumpFlags,
    pub(crate) execution: ParsedCliExecutionFlags,
}

/// Value-carrying CLI options extracted from argv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CliValueOptions {
    pub(crate) paths: CliPathOptions,
    pub(crate) diagnostics: CliDiagnosticOptions,
    pub(crate) command: CliCommandValueOptions,
    pub(crate) profile: Option<String>,
}

/// Path-like CLI values collected during value-option parsing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct CliPathOptions {
    pub(crate) cache_dir: Option<PathBuf>,
    pub(crate) output_path: Option<String>,
    pub(crate) roots: Vec<PathBuf>,
}

/// Diagnostic-related CLI values collected during value-option parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CliDiagnosticOptions {
    pub(crate) diagnostics_format: DiagnosticOutputFormat,
    pub(crate) max_errors: usize,
}

/// Command-specific CLI values that are neither paths nor diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CliCommandValueOptions {
    pub(crate) dump_core: CoreDumpMode,
    pub(crate) test_filter: Option<String>,
    pub(crate) debug_level: Option<DebugLevel>,
    pub(crate) tape: Option<TapeRequest>,
    /// `flux debug --script <file>`.
    pub(crate) debug_script: Option<PathBuf>,
    /// `flux debug --engine <address>`.
    pub(crate) debug_engine: Option<String>,
    /// `--opt-bisect-limit <n>` (hidden; proposal 0190 §13).
    pub(crate) opt_bisect_limit: Option<i64>,
    /// `--shuffle-seed <n>` (hidden; proposal 0190 §9).
    pub(crate) shuffle_seed: Option<u64>,
    /// `--metrics <file>` (hidden; proposal 0190 §15).
    pub(crate) metrics_path: Option<PathBuf>,
    /// `--stats-json <file>` (hidden).
    pub(crate) stats_json_path: Option<PathBuf>,
}

impl Default for CliDiagnosticOptions {
    /// Returns diagnostic option defaults used by the CLI parser.
    fn default() -> Self {
        Self { diagnostics_format: DiagnosticOutputFormat::Text, max_errors: DEFAULT_MAX_ERRORS }
    }
}

impl Default for CliCommandValueOptions {
    /// Returns command-specific option defaults used by the CLI parser.
    fn default() -> Self {
        Self {
            dump_core: CoreDumpMode::None,
            test_filter: None,
            debug_level: None,
            tape: None,
            debug_script: None,
            debug_engine: None,
            opt_bisect_limit: None,
            shuffle_seed: None,
            metrics_path: None,
            stats_json_path: None,
        }
    }
}

impl Default for CliValueOptions {
    /// Returns the value-option set with every option left at its CLI default.
    fn default() -> Self {
        Self {
            paths: CliPathOptions::default(),
            diagnostics: CliDiagnosticOptions::default(),
            command: CliCommandValueOptions::default(),
            profile: None,
        }
    }
}

/// Extracts grouped boolean and mode-like CLI flags in a single pass, removing them from argv.
pub(crate) fn extract_cli_flag_groups(args: &mut Vec<String>) -> ParsedCliFlags {
    let mut flags = ParsedCliFlags::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--verbose" => flags.runtime.verbose = remove_bool_flag(args, i),
            "--quiet" => flags.runtime.quiet = remove_bool_flag(args, i),
            "--leak-detector" => flags.runtime.leak_detector = remove_bool_flag(args, i),
            "--trace" => flags.runtime.trace = remove_bool_flag(args, i),
            "--trace-aether" => flags.runtime.trace_aether = remove_bool_flag(args, i),
            "--prof" => flags.runtime.profiling = remove_bool_flag(args, i),
            "--roots-only" => flags.execution.roots_only = remove_bool_flag(args, i),
            "--optimize" | "-O" => flags.language.enable_optimize = Some(remove_bool_flag(args, i)),
            "--no-optimize" => {
                args.remove(i);
                flags.language.enable_optimize = Some(false);
            }
            "--lto" => flags.language.lto = Some(remove_bool_flag(args, i)),
            "--no-lto" => {
                remove_bool_flag(args, i);
                flags.language.lto = Some(false);
            }
            "--analyze" | "-A" => flags.language.enable_analyze = remove_bool_flag(args, i),
            "--stats" => flags.runtime.show_stats = remove_bool_flag(args, i),
            "--pass-times" => flags.runtime.pass_times = remove_bool_flag(args, i),
            "--test" => flags.execution.test_mode = remove_bool_flag(args, i),
            "--strict" => flags.language.strict_mode = remove_bool_flag(args, i),
            "--no-strict" => {
                args.remove(i);
            }
            "--all-errors" => flags.execution.all_errors = remove_bool_flag(args, i),
            "--dump-repr" => flags.dumps.dump_repr = remove_bool_flag(args, i),
            "--dump-cfg" => flags.dumps.dump_cfg = remove_bool_flag(args, i),
            "--dump-aether" => {
                flags.dumps.dump_aether = AetherDumpMode::Summary;
                args.remove(i);
            }
            "--dump-aether=debug" => {
                flags.dumps.dump_aether = AetherDumpMode::Debug;
                args.remove(i);
            }
            "--dump-aether=plans" => {
                flags.dumps.dump_aether = AetherDumpMode::Plans;
                args.remove(i);
            }
            "--dump-lir" => flags.dumps.dump_lir = remove_bool_flag(args, i),
            "--dump-lir-llvm" => flags.dumps.dump_lir_llvm = remove_bool_flag(args, i),
            "--dump-debug-info" => flags.dumps.dump_debug_info = remove_bool_flag(args, i),
            "--native" => flags.backend.use_llvm = Some(remove_bool_flag(args, i)),
            "--vm" => {
                args.remove(i);
                flags.backend.use_llvm = Some(false);
            }
            "--emit-llvm" => flags.backend.emit_llvm = remove_bool_flag(args, i),
            "--emit-binary" => flags.backend.emit_binary = remove_bool_flag(args, i),
            "--debug-heap" => flags.backend.debug_heap = remove_bool_flag(args, i),
            "--leak-check" => flags.backend.leak_check = remove_bool_flag(args, i),
            "--no-cache" => flags.execution.no_cache = remove_bool_flag(args, i),
            "--verify-each" => flags.execution.verify_each = remove_bool_flag(args, i),
            "--deps" => flags.execution.clean_deps = remove_bool_flag(args, i),
            "--store" => flags.execution.clean_store = remove_bool_flag(args, i),
            "--offline" => flags.execution.offline = remove_bool_flag(args, i),
            "--locked" => flags.execution.locked = remove_bool_flag(args, i),
            // `--frozen` is the pair, not a third mode: a build that may
            // neither download nor decide anything new.
            "--frozen" => {
                let set = remove_bool_flag(args, i);
                flags.execution.offline |= set;
                flags.execution.locked |= set;
            }
            _ => {
                i += 1;
            }
        }
    }

    if flags.runtime.profiling {
        // Profiling requires fresh execution state, so it implies cache bypass.
        flags.execution.no_cache = true;
    }

    flags
}

/// Extracts value-carrying CLI options in a single pass, removing them from argv.
///
/// This keeps parsing allocation-light by mutating the existing argument buffer rather than
/// rebuilding intermediate collections for each option family.
pub(crate) fn extract_cli_value_options(args: &mut Vec<String>) -> Result<CliValueOptions, String> {
    let mut values = CliValueOptions::default();
    let mut i = 0;
    while i < args.len() {
        if let Some(value) = take_required_long_option(
            args,
            &mut i,
            "--cache-dir",
            "Error: --cache-dir requires a directory path.",
        )? {
            values.paths.cache_dir = Some(PathBuf::from(value));
            continue;
        }
        if let Some(profile) = take_required_long_option(
            args,
            &mut i,
            "--profile",
            "Error: --profile requires a profile name.",
        )? {
            if profile.is_empty() {
                return Err("Error: --profile requires a profile name.".to_string());
            }
            values.profile = Some(profile);
            continue;
        }
        if let Some(value) = consume_short_value_option(args, &mut i, "-o")? {
            values.paths.output_path = Some(value);
            continue;
        }
        if let Some(mode) = consume_dump_core_option(args, &mut i)? {
            values.command.dump_core = mode;
            continue;
        }
        if let Some(level) = consume_debug_option(args, &mut i)? {
            values.command.debug_level = Some(level);
            continue;
        }
        if let Some(path) = take_required_long_option(
            args,
            &mut i,
            "--record",
            "Usage: flux <file.flx> --record <tape>",
        )? {
            set_tape(&mut values, TapeRequest::Record(PathBuf::from(path)))?;
            continue;
        }
        if let Some(path) = take_required_long_option(
            args,
            &mut i,
            "--script",
            "Usage: flux debug <file.flx> --script <commands>",
        )? {
            values.command.debug_script = Some(PathBuf::from(path));
            continue;
        }
        if let Some(address) = take_required_long_option(
            args,
            &mut i,
            "--engine",
            "Usage: flux debug <file.flx> --engine <host:port>",
        )? {
            values.command.debug_engine = Some(address);
            continue;
        }
        if let Some(path) = take_required_long_option(
            args,
            &mut i,
            "--replay",
            "Usage: flux <file.flx> --replay <tape>",
        )? {
            set_tape(&mut values, TapeRequest::Replay(PathBuf::from(path)))?;
            continue;
        }
        if let Some(format) = consume_named_value_option(
            args,
            &mut i,
            "--format",
            "Usage: flux <file.flx> --format <text|json|json-compact>",
            parse_diagnostic_format,
        )? {
            values.diagnostics.diagnostics_format = format;
            continue;
        }
        if let Some(max_errors) = consume_named_value_option(
            args,
            &mut i,
            "--max-errors",
            "Usage: flux <file.flx> --max-errors <n>",
            parse_max_errors,
        )? {
            values.diagnostics.max_errors = max_errors;
            continue;
        }
        if let Some(limit) = consume_named_value_option(
            args,
            &mut i,
            "--opt-bisect-limit",
            "Usage: flux <file.flx> --opt-bisect-limit <n>",
            parse_opt_bisect_limit,
        )? {
            values.command.opt_bisect_limit = Some(limit);
            continue;
        }
        if let Some(seed) = consume_named_value_option(
            args,
            &mut i,
            "--shuffle-seed",
            "Usage: flux <file.flx> --shuffle-seed <n>",
            parse_shuffle_seed,
        )? {
            values.command.shuffle_seed = Some(seed);
            continue;
        }
        if let Some(path) = consume_named_value_option(
            args,
            &mut i,
            "--metrics",
            "Usage: flux <file.flx> --metrics <file>",
            |value| Ok(PathBuf::from(value)),
        )? {
            values.command.metrics_path = Some(path);
            continue;
        }
        if let Some(path) = consume_named_value_option(
            args,
            &mut i,
            "--stats-json",
            "Usage: flux <file.flx> --stats-json <file>",
            |value| Ok(PathBuf::from(value)),
        )? {
            values.command.stats_json_path = Some(path);
            continue;
        }
        if let Some(filter) = take_required_long_option(
            args,
            &mut i,
            "--test-filter",
            "Usage: flux <file.flx> --test --test-filter <pattern>",
        )? {
            values.command.test_filter = Some(filter);
            continue;
        }
        if let Some(root) = take_required_long_option(
            args,
            &mut i,
            "--root",
            "Usage: flux <file.flx> --root <path> [--root <path> ...]",
        )? {
            values.paths.roots.push(PathBuf::from(root));
            continue;
        }
        i += 1;
    }
    Ok(values)
}

/// Builds grouped driver flags from parsed CLI flag groups and value options.
pub(crate) fn build_driver_flags(parsed: ParsedCliFlags, values: CliValueOptions) -> DriverFlags {
    // Recorded for the whole process here, at the one place every command's
    // flags are assembled: the manifest resolver runs far below this and as a
    // child process, and both need to know.
    crate::driver::manifest_roots::set_resolution_mode(
        parsed.execution.offline,
        parsed.execution.locked,
    );
    crate::shared::opt_bisect::configure(values.command.opt_bisect_limit);
    crate::shared::shuffle::configure(values.command.shuffle_seed);
    crate::shared::verify_each::configure(parsed.execution.verify_each);
    crate::shared::pass_times::configure(parsed.runtime.pass_times);
    // Dumping the debug information needs some to dump.
    let cli_debug = if parsed.dumps.dump_debug_info {
        Some(DebugLevel::Full)
    } else {
        values.command.debug_level
    };
    DriverFlags {
        backend: DriverBackendFlags {
            selected: Backend::Vm,
            use_llvm: parsed.backend.use_llvm.unwrap_or(false),
            emit_llvm: parsed.backend.emit_llvm,
            emit_binary: parsed.backend.emit_binary,
            debug_heap: parsed.backend.debug_heap || parsed.backend.leak_check,
            leak_check: parsed.backend.leak_check,
            output_path: values.paths.output_path,
            program_path: None,
        },
        input: DriverInputFlags {
            input_path: None,
            roots: values.paths.roots,
            roots_only: parsed.execution.roots_only,
            test_filter: values.command.test_filter,
        },
        runtime: DriverRuntimeFlags {
            verbose: parsed.runtime.verbose,
            leak_detector: parsed.runtime.leak_detector,
            trace: parsed.runtime.trace,
            trace_aether: parsed.runtime.trace_aether,
            show_stats: parsed.runtime.show_stats,
            pass_times: parsed.runtime.pass_times,
            profiling: parsed.runtime.profiling,
            quiet: parsed.runtime.quiet,
            goal: crate::driver::mode::RunGoal::Run,
            tape: values.command.tape,
            metrics_path: values.command.metrics_path,
            stats_json_path: values.command.stats_json_path,
            // `flux debug` turns the debugger on; `--script` and `--engine`
            // only say where its commands come from.
            debugger: (values.command.debug_script.is_some()
                || values.command.debug_engine.is_some())
            .then_some(crate::driver::flags::DebuggerRequest {
                script: values.command.debug_script,
                engine: values.command.debug_engine,
            }),
        },
        dumps: DriverDumpFlags {
            dump_repr: parsed.dumps.dump_repr,
            dump_cfg: parsed.dumps.dump_cfg,
            dump_core: values.command.dump_core,
            dump_aether: parsed.dumps.dump_aether,
            dump_lir: parsed.dumps.dump_lir,
            dump_lir_llvm: parsed.dumps.dump_lir_llvm,
            dump_debug_info: parsed.dumps.dump_debug_info,
        },
        diagnostics: DriverDiagnosticFlags {
            max_errors: values.diagnostics.max_errors,
            diagnostics_format: values.diagnostics.diagnostics_format,
            all_errors: parsed.execution.all_errors,
        },
        cache: DriverCacheFlags {
            cache_dir: values.paths.cache_dir,
            // A shuffled build must not write a cache that unshuffled runs
            // read, nor read one an unshuffled run wrote (0190 §9). A checked
            // build must run every pass, which a cached module skips (§14).
            no_cache: parsed.execution.no_cache
                || crate::shared::shuffle::is_active()
                || crate::shared::verify_each::is_active(),
            clean_deps: parsed.execution.clean_deps,
            clean_store: parsed.execution.clean_store,
            offline: parsed.execution.offline,
            locked: parsed.execution.locked,
        },
        language: DriverLanguageFlags {
            enable_optimize: parsed.language.enable_optimize.unwrap_or(false),
            enable_analyze: parsed.language.enable_analyze,
            strict_mode: parsed.language.strict_mode,
            debug_level: cli_debug.unwrap_or_default(),
            lto: parsed.language.lto.unwrap_or(false),
        },
        profile: crate::driver::flags::DriverProfileFlags {
            name: values.profile,
            resolved: None,
            cli_use_llvm: parsed.backend.use_llvm,
            cli_optimize: parsed.language.enable_optimize,
            cli_debug,
            cli_lto: parsed.language.lto,
        },
    }
    .finalize_backend()
}

/// Removes a present boolean flag from the mutable argument buffer and returns `true`.
fn remove_bool_flag(args: &mut Vec<String>, index: usize) -> bool {
    args.remove(index);
    true
}

/// Consumes a `--flag value` or `--flag=value` long option and returns its string payload.
///
/// The matched option is removed from `args` so subsequent parsing passes see only unhandled
/// positional arguments and options.
fn take_required_long_option(
    args: &mut Vec<String>,
    index: &mut usize,
    flag: &str,
    missing_value: &str,
) -> Result<Option<String>, String> {
    if args[*index] == flag {
        args.remove(*index);
        if *index < args.len() {
            return Ok(Some(args.remove(*index)));
        }
        return Err(missing_value.to_string());
    }
    if let Some(value) = args[*index].strip_prefix(&format!("{flag}=")) {
        let value = value.to_string();
        args.remove(*index);
        return Ok(Some(value));
    }
    Ok(None)
}

/// Consumes a named long option and parses its value with the provided parser.
fn consume_named_value_option<T>(
    args: &mut Vec<String>,
    index: &mut usize,
    flag: &str,
    missing_value: &str,
    parse: impl FnOnce(String) -> Result<T, String>,
) -> Result<Option<T>, String> {
    take_required_long_option(args, index, flag, missing_value)?.map(parse).transpose()
}

/// Consumes a short option like `-o value` and returns the provided value.
///
/// This helper is intentionally narrow because the CLI only accepts a small set of short options
/// and treating them explicitly keeps parsing logic cheap and easy to follow.
fn consume_short_value_option(
    args: &mut Vec<String>,
    index: &mut usize,
    flag: &str,
) -> Result<Option<String>, String> {
    if args[*index] != flag {
        return Ok(None);
    }
    args.remove(*index);
    if *index < args.len() {
        return Ok(Some(args.remove(*index)));
    }
    Err(format!("Error: {flag} requires an output path argument."))
}

/// Consumes `--dump-core`, alone or with `=debug` or `=lowered`, and returns the dump mode.
///
/// The parser rejects every other value so dump-surface selection stays aligned with the
/// supported Core dump modes.
fn consume_dump_core_option(
    args: &mut Vec<String>,
    index: &mut usize,
) -> Result<Option<CoreDumpMode>, String> {
    if args[*index] == "--dump-core" {
        args.remove(*index);
        return Ok(Some(CoreDumpMode::Readable));
    }
    let Some(value) = args[*index].strip_prefix("--dump-core=") else {
        return Ok(None);
    };
    let mode = match value {
        "debug" => CoreDumpMode::Debug,
        "lowered" => CoreDumpMode::Lowered,
        _ => {
            return Err("Error: --dump-core expects no value, `debug` or `lowered`.".to_string());
        }
    };
    args.remove(*index);
    Ok(Some(mode))
}

/// Records the one tape request a run may carry.
fn set_tape(values: &mut CliValueOptions, request: TapeRequest) -> Result<(), String> {
    if values.command.tape.is_some() {
        return Err("Error: a run takes one of --record and --replay, once.".to_string());
    }
    values.command.tape = Some(request);
    Ok(())
}

/// Consumes `-g`, `--debug`, `--debug=full` or `--no-debug`, which overrides a
/// profile that sets `debug`.
fn consume_debug_option(
    args: &mut Vec<String>,
    index: &mut usize,
) -> Result<Option<DebugLevel>, String> {
    let level = match args[*index].as_str() {
        "-g" | "--debug" | "--debug=full" => DebugLevel::Full,
        "--no-debug" => DebugLevel::None,
        other if other.starts_with("--debug=") => {
            return Err("Error: --debug expects no value, or `full`.".to_string());
        }
        _ => return Ok(None),
    };
    args.remove(*index);
    Ok(Some(level))
}

/// Parses a diagnostic format token into a concrete driver rendering mode.
fn parse_diagnostic_format(value: String) -> Result<DiagnosticOutputFormat, String> {
    let format = match value.as_str() {
        "text" => DiagnosticOutputFormat::Text,
        "json" => DiagnosticOutputFormat::Json,
        "json-compact" => DiagnosticOutputFormat::JsonCompact,
        _ => return Err("Error: --format expects one of: text, json, json-compact.".to_string()),
    };
    Ok(format)
}

/// Parses the `--max-errors` payload into a concrete error limit.
fn parse_max_errors(value: String) -> Result<usize, String> {
    usize::from_str(&value)
        .map_err(|_| "Error: --max-errors expects a non-negative integer.".to_string())
}

/// Parses the `--opt-bisect-limit` payload: a rewrite count, or -1.
fn parse_opt_bisect_limit(value: String) -> Result<i64, String> {
    i64::from_str(&value).ok().filter(|n| *n >= -1).ok_or_else(|| {
        "Error: --opt-bisect-limit expects -1 or a non-negative integer.".to_string()
    })
}

/// Parses the `--shuffle-seed` payload: any non-negative integer.
fn parse_shuffle_seed(value: String) -> Result<u64, String> {
    u64::from_str(&value)
        .map_err(|_| "Error: --shuffle-seed expects a non-negative integer.".to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        CliCommandValueOptions, CliDiagnosticOptions, CliPathOptions, ParsedCliBackendFlags,
        ParsedCliDumpFlags, ParsedCliExecutionFlags, ParsedCliFlags, ParsedCliLanguageFlags,
        ParsedCliRuntimeFlags, build_driver_flags, extract_cli_flag_groups,
        extract_cli_value_options,
    };
    #[cfg(feature = "llvm")]
    use crate::driver::backend::Backend;
    use crate::driver::{AetherDumpMode, CoreDumpMode, DiagnosticOutputFormat};
    use std::path::Path;

    #[test]
    fn extract_flags_groups_boolean_switches_and_aliases() {
        let mut args = vec![
            "flux".into(),
            "file.flx".into(),
            "--verbose".into(),
            "-O".into(),
            "--dump-aether=debug".into(),
            "--emit-binary".into(),
            "--debug-heap".into(),
            "--prof".into(),
        ];

        let parsed = extract_cli_flag_groups(&mut args);

        assert!(parsed.runtime.verbose);
        assert_eq!(parsed.language.enable_optimize, Some(true));
        assert_eq!(parsed.dumps.dump_aether, AetherDumpMode::Debug);
        assert!(parsed.backend.emit_binary);
        assert!(parsed.backend.debug_heap);
        assert!(parsed.runtime.profiling);
        assert!(parsed.execution.no_cache);
        assert_eq!(args, vec!["flux".to_string(), "file.flx".to_string()]);
    }

    #[test]
    fn extract_flags_preserves_native_backend_requests_for_later_validation() {
        let mut args =
            vec!["flux".into(), "file.flx".into(), "--native".into(), "--dump-lir-llvm".into()];

        let parsed = extract_cli_flag_groups(&mut args);

        assert_eq!(parsed.backend.use_llvm, Some(true));
        assert!(parsed.dumps.dump_lir_llvm);
        assert_eq!(args, vec!["flux".to_string(), "file.flx".to_string()]);
    }

    #[test]
    fn verify_each_is_taken_from_the_arguments() {
        let mut args = vec!["flux".into(), "file.flx".into(), "--verify-each".into()];

        let parsed = extract_cli_flag_groups(&mut args);

        assert!(parsed.execution.verify_each);
        assert_eq!(args, vec!["flux".to_string(), "file.flx".to_string()]);
    }

    #[test]
    fn pass_times_is_taken_from_the_arguments() {
        let mut args = vec!["flux".into(), "file.flx".into(), "--pass-times".into()];

        let parsed = extract_cli_flag_groups(&mut args);

        assert!(parsed.runtime.pass_times);
        assert_eq!(args, vec!["flux".to_string(), "file.flx".to_string()]);
    }

    #[test]
    fn extract_value_options_handles_mixed_value_forms() {
        let mut args = vec![
            "flux".into(),
            "run".into(),
            "file.flx".into(),
            "--cache-dir=.flux-cache".into(),
            "--format".into(),
            "json-compact".into(),
            "--max-errors=12".into(),
            "--test-filter".into(),
            "arith".into(),
            "--root=examples".into(),
            "--root".into(),
            "tests".into(),
            "--dump-core=debug".into(),
            "-o".into(),
            "out.ll".into(),
        ];

        let values = extract_cli_value_options(&mut args).unwrap();

        assert_eq!(values.paths.cache_dir.as_deref(), Some(Path::new(".flux-cache")));
        assert_eq!(values.diagnostics.diagnostics_format, DiagnosticOutputFormat::JsonCompact);
        assert_eq!(values.diagnostics.max_errors, 12);
        assert_eq!(values.command.test_filter.as_deref(), Some("arith"));
        assert_eq!(values.command.dump_core, CoreDumpMode::Debug);
        assert_eq!(values.paths.output_path.as_deref(), Some("out.ll"));
        assert_eq!(values.paths.roots.len(), 2);
        assert_eq!(args, vec!["flux".to_string(), "run".to_string(), "file.flx".to_string()]);
    }

    #[test]
    fn extract_value_options_takes_the_stats_json_file() {
        let mut args =
            vec!["flux".into(), "file.flx".into(), "--stats-json".into(), "stats.json".into()];

        let values = extract_cli_value_options(&mut args).unwrap();

        assert_eq!(values.command.stats_json_path.as_deref(), Some(Path::new("stats.json")));
        assert_eq!(args, vec!["flux".to_string(), "file.flx".to_string()]);
    }

    #[test]
    fn extract_value_options_rejects_missing_cache_dir_value() {
        let mut args = vec!["flux".into(), "file.flx".into(), "--cache-dir".into()];

        let err = extract_cli_value_options(&mut args).unwrap_err();

        assert!(err.contains("--cache-dir"));
    }

    #[test]
    fn extract_value_options_rejects_invalid_max_errors() {
        let mut args = vec!["flux".into(), "file.flx".into(), "--max-errors=abc".into()];

        let err = extract_cli_value_options(&mut args).unwrap_err();

        assert!(err.contains("--max-errors"));
    }

    #[test]
    fn extract_value_options_rejects_invalid_dump_core_value() {
        let mut args = vec!["flux".into(), "file.flx".into(), "--dump-core=raw".into()];

        let err = extract_cli_value_options(&mut args).unwrap_err();

        assert!(err.contains("--dump-core"));
    }

    #[test]
    fn extract_value_options_reads_each_debug_spelling() {
        use crate::debuginfo::DebugLevel;
        for (flag, level) in [
            ("-g", DebugLevel::Full),
            ("--debug", DebugLevel::Full),
            ("--debug=full", DebugLevel::Full),
            ("--no-debug", DebugLevel::None),
        ] {
            let mut args = vec!["flux".into(), "file.flx".into(), flag.into()];
            let values = extract_cli_value_options(&mut args).unwrap();
            assert_eq!(values.command.debug_level, Some(level), "{flag}");
            assert_eq!(args, vec!["flux".to_string(), "file.flx".to_string()]);
        }
    }

    #[test]
    fn extract_value_options_rejects_an_unknown_debug_level() {
        for flag in ["--debug=none", "--debug=", "--debug=lines"] {
            let mut args = vec!["flux".into(), "file.flx".into(), flag.into()];
            let err = extract_cli_value_options(&mut args).unwrap_err();
            assert!(err.contains("--debug"), "{flag}: {err}");
        }
    }

    #[test]
    fn dump_debug_info_implies_full_debug_information() {
        use crate::debuginfo::DebugLevel;
        let build = |extra: &[&str]| {
            let mut args: Vec<String> =
                ["flux", "file.flx"].iter().chain(extra).map(|arg| arg.to_string()).collect();
            let parsed = extract_cli_flag_groups(&mut args);
            let values = extract_cli_value_options(&mut args).unwrap();
            build_driver_flags(parsed, values)
        };

        let dump = build(&["--dump-debug-info"]);
        assert!(dump.dumps.dump_debug_info);
        assert_eq!(dump.language.debug_level, DebugLevel::Full);

        assert_eq!(build(&[]).language.debug_level, DebugLevel::None);
    }

    #[test]
    fn leak_check_implies_the_debug_heap() {
        let build = |extra: &[&str]| {
            let mut args: Vec<String> =
                ["flux", "file.flx"].iter().chain(extra).map(|arg| arg.to_string()).collect();
            let parsed = extract_cli_flag_groups(&mut args);
            let values = extract_cli_value_options(&mut args).unwrap();
            build_driver_flags(parsed, values)
        };

        let leak = build(&["--leak-check"]);
        assert!(leak.backend.leak_check);
        assert!(leak.backend.debug_heap);

        let heap = build(&["--debug-heap"]);
        assert!(heap.backend.debug_heap);
        assert!(!heap.backend.leak_check);
    }

    #[test]
    fn extract_value_options_rejects_invalid_diagnostics_format() {
        let mut args = vec!["flux".into(), "file.flx".into(), "--format=yaml".into()];

        let err = extract_cli_value_options(&mut args).unwrap_err();

        assert!(err.contains("--format"));
    }

    #[test]
    fn extract_value_options_rejects_missing_root_value() {
        let mut args = vec!["flux".into(), "file.flx".into(), "--root".into()];

        let err = extract_cli_value_options(&mut args).unwrap_err();

        assert!(err.contains("--root"));
    }

    #[test]
    fn extract_value_options_rejects_missing_test_filter_value() {
        let mut args = vec!["flux".into(), "file.flx".into(), "--test-filter".into()];

        let err = extract_cli_value_options(&mut args).unwrap_err();

        assert!(err.contains("--test-filter"));
    }

    #[test]
    fn extract_value_options_rejects_missing_output_value() {
        let mut args = vec!["flux".into(), "file.flx".into(), "-o".into()];

        let err = extract_cli_value_options(&mut args).unwrap_err();

        assert!(err.contains("-o"));
    }

    #[test]
    fn build_driver_flags_preserves_grouped_flag_layout() {
        let flags = build_driver_flags(
            ParsedCliFlags {
                runtime: ParsedCliRuntimeFlags {
                    verbose: true,
                    profiling: true,
                    ..ParsedCliRuntimeFlags::default()
                },
                language: ParsedCliLanguageFlags {
                    enable_optimize: Some(true),
                    ..ParsedCliLanguageFlags::default()
                },
                dumps: ParsedCliDumpFlags { dump_cfg: true, ..ParsedCliDumpFlags::default() },
                backend: ParsedCliBackendFlags {
                    emit_llvm: true,
                    ..ParsedCliBackendFlags::default()
                },
                execution: ParsedCliExecutionFlags {
                    no_cache: true,
                    ..ParsedCliExecutionFlags::default()
                },
            },
            super::CliValueOptions {
                paths: CliPathOptions {
                    output_path: Some("out.ll".into()),
                    ..CliPathOptions::default()
                },
                diagnostics: CliDiagnosticOptions::default(),
                command: CliCommandValueOptions::default(),
                profile: None,
            },
        );

        assert!(flags.runtime.verbose);
        assert!(flags.language.enable_optimize);
        assert!(flags.dumps.dump_cfg);
        assert!(flags.backend.emit_llvm);
        assert!(flags.cache.no_cache);
        #[cfg(feature = "llvm")]
        assert_eq!(flags.backend.selected, Backend::Native);
    }
}
