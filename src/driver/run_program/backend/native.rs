use std::path::PathBuf;
use std::time::Instant;

use crate as flux;
#[cfg(feature = "llvm")]
use crate::driver::progress;
use crate::driver::shared::{
    DriverCacheConfig, DriverCompileConfig, DriverDiagnosticConfig, DriverRuntimeConfig,
};
#[cfg(feature = "llvm")]
use crate::driver::{
    backend_policy::{
        native_binary_up_to_date_banner, native_lir_lowering_banner, native_module_lowering_banner,
    },
    pipeline::native::{
        NativeParallelCompileRequest, compile_native_modules_parallel,
        compile_native_support_object, compile_program_object,
        constructors::{constructor_names, tag_clash_error},
        locate_runtime_lib_dir,
    },
    pipeline::program::merge_programs,
    reporting::{
        report::{
            AetherTraceContext, ArtifactStats, CompileStats, ExecuteStats, Phase, RunStats,
            TraceBackend, print_aether_trace, print_pass_times, print_stats, write_stats_json,
        },
        runtime_errors::render_native_runtime_error,
    },
    shared::emit_diagnostics_or_exit,
    support::shared::{DiagnosticRenderRequest, emit_diagnostics},
};
#[cfg(feature = "llvm")]
use flux::shared::pass_times;
#[cfg(feature = "llvm")]
use flux::syntax::{module_graph::ModuleKind, program::Program};
use flux::{diagnostics::Diagnostic, syntax::module_graph::ModuleGraph};
#[cfg(feature = "llvm")]
use std::collections::HashSet;
#[cfg(all(feature = "llvm", unix))]
use std::os::unix::process::ExitStatusExt;

#[cfg(feature = "llvm")]
/// The record of what `binary` was last linked from, in the cache rather than
/// beside the binary, which may be in a folder the user sees.
///
/// `artifact_stem` hashes a file's real path, or the path as given when there
/// is no file. Only the folder exists before the first link, so its real path
/// is taken here: otherwise the name changes once the binary is there.
fn link_stamp_path(
    cache_layout: &flux::shared::cache_paths::CacheLayout,
    binary: &std::path::Path,
) -> PathBuf {
    let absolute = std::path::absolute(binary).unwrap_or_else(|_| binary.to_path_buf());
    let real = absolute
        .parent()
        .and_then(|folder| folder.canonicalize().ok())
        .zip(absolute.file_name())
        .map_or_else(|| absolute.clone(), |(folder, name)| folder.join(name));
    let stem = flux::shared::cache_paths::artifact_stem(&real);
    cache_layout.link_records_dir().join(stem)
}

#[cfg(feature = "llvm")]
/// Formats a native child-process termination when no Flux runtime panic text is available.
fn native_exit_summary(status: &std::process::ExitStatus) -> String {
    #[cfg(unix)]
    {
        if let Some(signal) = status.signal() {
            let (name, reason) = match signal {
                4 => ("SIGILL", "illegal instruction"),
                6 => ("SIGABRT", "process aborted"),
                8 => ("SIGFPE", "arithmetic exception"),
                9 => ("SIGKILL", "process killed"),
                11 => ("SIGSEGV", "invalid memory access"),
                13 => ("SIGPIPE", "broken pipe"),
                14 => ("SIGALRM", "alarm timer expired"),
                15 => ("SIGTERM", "termination requested"),
                _ => ("signal", "native program crashed"),
            };
            return format!("native program terminated by signal {signal} ({name}): {reason}");
        }
    }

    match status.code() {
        Some(code) => format!("native program exited with status {code}"),
        None => "native program terminated without an exit code".to_string(),
    }
}

#[cfg(feature = "llvm")]
/// Renders the native Aether trace header and ownership report, exiting on diagnostics.
fn emit_native_aether_trace(
    input: &mut NativeProgramInput<'_>,
    program: &Program,
    cache: DriverCacheConfig<'_>,
    compile: DriverCompileConfig,
    diagnostics: DriverDiagnosticConfig,
) {
    input.compiler.infer_expr_types_for_program(program);
    input.compiler.enable_owned_clones(program);
    match input.compiler.render_aether_report(program, compile.enable_optimize, false) {
        Ok(report) => print_aether_trace(
            AetherTraceContext {
                path: input.path,
                backend: TraceBackend::Native,
                pipeline: "AST -> Core -> LIR -> LLVM -> native",
                cache: Some(if cache.no_cache { "disabled" } else { "enabled" }),
                optimize: compile.enable_optimize,
                analyze: compile.enable_analyze,
                strict: compile.strict_mode,
                module_count: Some(input.module_count),
            },
            &report,
        ),
        Err(diag) => emit_diagnostics_or_exit(
            &[diag],
            input.path,
            input.source,
            input.is_multimodule,
            diagnostics,
        ),
    }
}

#[cfg_attr(not(feature = "llvm"), allow(dead_code))]
/// Frontend state already prepared by the pipeline before native execution starts.
pub(crate) struct NativeProgramInput<'a> {
    pub(crate) graph: &'a ModuleGraph,
    pub(crate) compiler: &'a mut flux::compiler::Compiler,
    pub(crate) path: &'a str,
    pub(crate) source: &'a str,
    pub(crate) is_multimodule: bool,
    pub(crate) module_count: usize,
    pub(crate) parse_ms: f64,
    pub(crate) compile_start: Instant,
    pub(crate) all_diagnostics: &'a mut Vec<Diagnostic>,
}

#[cfg_attr(not(feature = "llvm"), allow(dead_code))]
#[derive(Debug, Clone)]
/// Output-target settings for the native backend.
pub(crate) struct NativeOutputConfig {
    pub(crate) emit_llvm: bool,
    pub(crate) emit_binary: bool,
    /// Link `libflux_rt_debug.a` (0188 S10c).
    pub(crate) debug_heap: bool,
    /// Ask the debug heap to report blocks live at exit (0190 S15).
    pub(crate) leak_check: bool,
    pub(crate) output_path: Option<String>,
    /// Where a package keeps this program (`DriverBackendFlags::program_path`).
    pub(crate) program_path: Option<PathBuf>,
    /// Link the program and stop.
    pub(crate) build_only: bool,
    /// The entry file has a `main`: a library has none, and isn't linked.
    pub(crate) has_main: bool,
    pub(crate) stats_json_path: Option<PathBuf>,
}

#[cfg_attr(not(feature = "llvm"), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
/// Driver reporting labels and runtime error rendering settings for native execution.
pub(crate) struct NativeReportConfig {
    pub(crate) render_runtime_error: bool,
    pub(crate) compile_backend_label: &'static str,
    pub(crate) execute_backend_label: &'static str,
}

#[cfg_attr(not(feature = "llvm"), allow(dead_code))]
/// Grouped request consumed by the native backend coordinator.
pub(crate) struct NativeRunRequest<'a> {
    pub(crate) program: NativeProgramInput<'a>,
    pub(crate) cache: DriverCacheConfig<'a>,
    pub(crate) diagnostics: DriverDiagnosticConfig,
    pub(crate) compile: DriverCompileConfig,
    pub(crate) runtime: DriverRuntimeConfig,
    pub(crate) output: NativeOutputConfig,
    pub(crate) report: NativeReportConfig,
}

#[cfg(feature = "llvm")]
/// Resolves the binary or temporary output path used by the native backend.
fn native_output_path(request: &NativeRunRequest<'_>) -> PathBuf {
    // A debug-heap binary links another runtime, so it has a name of its own
    // (0188 S10c).
    let kind = match flux::llvm::pipeline::RuntimeVariant::from_env(request.output.debug_heap) {
        flux::llvm::pipeline::RuntimeVariant::DebugHeap => ".debug-heap",
        flux::llvm::pipeline::RuntimeVariant::Sanitize => ".sanitize",
        flux::llvm::pipeline::RuntimeVariant::Tsan => ".tsan",
        flux::llvm::pipeline::RuntimeVariant::Plain | flux::llvm::pipeline::RuntimeVariant::Lto => {
            ""
        }
    };
    request.output.output_path.as_ref().map(PathBuf::from).unwrap_or_else(|| {
        if let Some(program) = &request.output.program_path
            && (request.output.build_only || !request.cache.no_cache)
        {
            let name = program.file_name().and_then(|name| name.to_str()).unwrap_or("program");
            program.with_file_name(format!("{name}{kind}"))
        } else if request.output.emit_binary {
            PathBuf::from(request.program.path.strip_suffix(".flx").unwrap_or(request.program.path))
        } else if !request.cache.no_cache {
            let bin_name = std::path::Path::new(request.program.path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("program");
            request.cache.cache_layout.native_dir().join(format!("{bin_name}{kind}.bin"))
        } else {
            native_temp_dir(request.cache.cache_layout).join("program")
        }
    })
}

#[cfg(feature = "llvm")]
/// Whether the program's debug heap was asked for its counts
/// (`FLUX_HEAP_STATS`, read by the runtime the same way).
fn heap_stats_wanted() -> bool {
    std::env::var("FLUX_HEAP_STATS").is_ok_and(|value| !value.is_empty() && value != "0")
}

#[cfg(feature = "llvm")]
/// Counts source lines across every module in the execution graph for analytics reporting.
fn total_graph_source_lines(graph: &ModuleGraph) -> usize {
    graph
        .topo_order()
        .iter()
        .map(|node| std::fs::read_to_string(&node.path).map(|s| s.lines().count()).unwrap_or(0))
        .sum()
}

#[cfg_attr(not(feature = "llvm"), allow(dead_code))]
/// Runs the native backend from already-prepared frontend and pipeline state.
pub(crate) fn run_native_backend(request: NativeRunRequest<'_>) {
    #[cfg(feature = "llvm")]
    {
        let mut request = request;
        let native_program = if request.runtime.trace_aether || request.output.emit_llvm {
            Some(merge_programs(
                request.program.graph.topo_order().into_iter().map(|node| &node.program),
            ))
        } else {
            None
        };

        if request.output.emit_llvm {
            let native_program =
                native_program.as_ref().expect("native program should exist for LLVM emission");
            if request.runtime.trace_aether {
                emit_native_aether_trace(
                    &mut request.program,
                    native_program,
                    request.cache,
                    request.compile,
                    request.diagnostics,
                );
            } else {
                request.program.compiler.infer_expr_types_for_program(native_program);
            }
            progress::hide();
            progress::detail(native_lir_lowering_banner());
            let lowering = pass_times::start("native lowering");
            let mut llvm_module = match request
                .program
                .compiler
                .lower_to_lir_llvm_module(native_program, request.compile.enable_optimize)
            {
                Ok(m) => m,
                Err(diag) => {
                    emit_diagnostics(DiagnosticRenderRequest {
                        diagnostics: &[diag],
                        default_file: Some(request.program.path),
                        default_source: Some(request.program.source),
                        show_file_headers: request.program.is_multimodule,
                        max_errors: request.diagnostics.max_errors,
                        format: request.diagnostics.diagnostics_format,
                        all_errors: request.diagnostics.all_errors,
                        text_to_stderr: true,
                    });
                    std::process::exit(1);
                }
            };
            llvm_module.target_triple = Some(flux::llvm::target::host_triple());
            llvm_module.data_layout = flux::llvm::target::host_data_layout();
            let ll_text = flux::llvm::render_module(&llvm_module);
            drop(lowering);
            print_pass_times();
            if let Some(ref out) = request.output.output_path {
                if let Err(e) = std::fs::write(out, &ll_text) {
                    eprintln!("Failed to write LLVM IR: {e}");
                    std::process::exit(1);
                }
                println!("Emitted LLVM IR: {out}");
            } else {
                println!("{ll_text}");
            }
            return;
        }

        let frontend_ms = request.program.compile_start.elapsed().as_secs_f64() * 1000.0;
        let runtime = flux::llvm::pipeline::RuntimeVariant::for_build(
            request.output.debug_heap,
            request.cache.cache_layout.is_lto(),
        );
        let runtime_lib_dir = pass_times::time("c runtime", || locate_runtime_lib_dir(runtime));
        if request.runtime.verbose {
            eprintln!("[lir→llvm] toolchain: {}", flux::llvm::pipeline::toolchain_info());
        }
        if let Some(clash) =
            tag_clash_error(request.program.graph, &request.program.compiler.interner)
        {
            request.program.all_diagnostics.push(clash);
            emit_diagnostics_or_exit(
                request.program.all_diagnostics,
                request.program.path,
                request.program.source,
                request.program.is_multimodule,
                request.diagnostics,
            );
        }
        progress::detail(native_module_lowering_banner());
        let native_modules_start = Instant::now();
        let mut object_paths = match compile_native_modules_parallel(
            NativeParallelCompileRequest {
                graph: request.program.graph,
                cache_layout: request.cache.cache_layout,
                no_cache: request.cache.no_cache,
                strict_mode: request.compile.strict_mode,
                enable_optimize: request.compile.enable_optimize,
                enable_analyze: request.compile.enable_analyze,
                debug_level: request.compile.debug_level,
                base_interner: &request.program.compiler.interner,
            },
            request.program.all_diagnostics,
        ) {
            Ok(paths) => paths,
            Err(err) => {
                emit_diagnostics(DiagnosticRenderRequest {
                    diagnostics: request.program.all_diagnostics,
                    default_file: Some(request.program.path),
                    default_source: Some(request.program.source),
                    show_file_headers: request.program.is_multimodule,
                    max_errors: request.diagnostics.max_errors,
                    format: request.diagnostics.diagnostics_format,
                    all_errors: request.diagnostics.all_errors,
                    text_to_stderr: true,
                });
                print_pass_times();
                progress::error(&format!("llvm module pipeline failed: {err}"));
                std::process::exit(1);
            }
        };
        let native_modules_ms = native_modules_start.elapsed().as_secs_f64() * 1000.0;
        let support_start = Instant::now();
        let support_object = pass_times::time("support object", || {
            compile_native_support_object(
                request.cache.cache_layout,
                request.cache.no_cache,
                request.compile.enable_optimize,
            )
        });
        match support_object {
            Ok(support_object) => {
                object_paths.insert(0, support_object);
            }
            Err(err) => {
                progress::error(&err);
                std::process::exit(1);
            }
        }
        let support_ms = support_start.elapsed().as_secs_f64() * 1000.0;

        let archive_start = Instant::now();
        let archiving = pass_times::start("archive");
        let flow_object_paths: HashSet<PathBuf> = request
            .program
            .graph
            .topo_order()
            .iter()
            .filter(|node| node.kind == ModuleKind::FlowStdlib)
            .filter_map(|node| {
                let module_stem = node.path.file_stem()?.to_str()?;
                object_paths
                    .iter()
                    .find(|obj| {
                        obj.file_name()
                            .and_then(|f| f.to_str())
                            .is_some_and(|f| f.starts_with(&format!("{module_stem}-")))
                    })
                    .cloned()
            })
            .collect();
        let std_lib_objects: Vec<PathBuf> =
            object_paths.iter().filter(|p| flow_object_paths.contains(*p)).cloned().collect();

        let link_paths = if std_lib_objects.len() >= 2 && !request.cache.no_cache {
            let archive_name = if request.compile.enable_optimize {
                "libflux_std_O2.a"
            } else {
                "libflux_std_O0.a"
            };
            let archive_path = request.cache.cache_layout.native_dir().join(archive_name);
            let need_rebuild =
                !flux::llvm::pipeline::archive_is_up_to_date(&std_lib_objects, &archive_path);
            if need_rebuild {
                if let Err(err) =
                    flux::llvm::pipeline::create_archive(&std_lib_objects, &archive_path)
                {
                    progress::note(&format!(
                        "warning: failed to create libflux_std.a: {err}, falling back to individual .o files"
                    ));
                    object_paths.clone()
                } else {
                    let std_set: HashSet<PathBuf> = std_lib_objects.iter().cloned().collect();
                    let mut paths: Vec<PathBuf> =
                        object_paths.iter().filter(|p| !std_set.contains(*p)).cloned().collect();
                    paths.push(archive_path);
                    paths
                }
            } else {
                let std_set: HashSet<PathBuf> = std_lib_objects.iter().cloned().collect();
                let mut paths: Vec<PathBuf> =
                    object_paths.iter().filter(|p| !std_set.contains(*p)).cloned().collect();
                paths.push(archive_path);
                paths
            }
        } else {
            object_paths.clone()
        };
        // The hash a tape names this program by, so the program records and
        // replays on its own too: under a debugger, or from an editor.
        let mut link_paths = link_paths;
        let program_hash = crate::driver::replay_session::native_program_hash(
            request.program.graph,
            std::path::Path::new(request.program.path),
        );
        match compile_program_object(
            request.cache.cache_layout,
            request.cache.no_cache,
            &program_hash,
            &constructor_names(request.program.graph, &request.program.compiler.interner),
        ) {
            Ok(object) => link_paths.push(object),
            Err(err) => {
                progress::error(&err);
                std::process::exit(1);
            }
        }
        drop(archiving);
        let archive_ms = archive_start.elapsed().as_secs_f64() * 1000.0;

        emit_diagnostics_or_exit(
            request.program.all_diagnostics,
            request.program.path,
            request.program.source,
            true,
            request.diagnostics,
        );

        if request.runtime.trace_aether {
            progress::hide();
            let native_program =
                native_program.as_ref().expect("native program should exist for Aether tracing");
            emit_native_aether_trace(
                &mut request.program,
                native_program,
                request.cache,
                request.compile,
                request.diagnostics,
            );
        }

        if request.output.build_only && !request.output.has_main {
            print_pass_times();
            progress::finish();
            return;
        }

        let out = native_output_path(&request);
        // The uncached scratch path now lives under the project build tree, so make
        // sure its directory exists before the linker writes the binary.
        if let Some(parent) = out.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let link_start = Instant::now();
        let linking = pass_times::start("link");
        // @KI-360: a binary is reused only when it was linked from these very
        // files. That nothing was compiled now doesn't say so: the objects may
        // come from a run before the last one, or from other settings.
        //
        // A run with a tape reuses the binary, which reads the tape at run
        // time. A `-g` binary on Windows also needs its PDB (0188 S11).
        let debug = request.compile.debug_level.is_enabled();
        let pdb_ready = !(debug && cfg!(windows)) || flux::llvm::pipeline::pdb_path(&out).exists();
        let stamp_path = link_stamp_path(request.cache.cache_layout, &out);
        let stamp = flux::llvm::pipeline::link_stamp(
            &link_paths,
            runtime_lib_dir.as_deref(),
            runtime,
            debug,
        );
        let binary_up_to_date = !request.cache.no_cache
            && !request.output.emit_binary
            && pdb_ready
            && flux::llvm::pipeline::linked_exe_path(&out).exists()
            && std::fs::read_to_string(&stamp_path).is_ok_and(|linked| linked == stamp);
        if !binary_up_to_date {
            progress::linking(&out);
            // A link that fails or is interrupted must not leave the old record.
            let _ = std::fs::remove_file(&stamp_path);
            // Debuggers ignore the debug information of another link.
            let _ = std::fs::remove_dir_all(flux::llvm::pipeline::dsym_path(&out));
        }

        // The linker's own objects hold the lines a stack trace reads, so they
        // are kept, where the module objects of an ordinary build are.
        let lto_objects = request.cache.cache_layout.is_lto().then(|| {
            if request.cache.no_cache {
                native_temp_dir(request.cache.cache_layout)
            } else {
                stamp_path.with_extension("lto")
            }
        });
        if binary_up_to_date {
            if request.runtime.verbose {
                progress::detail(native_binary_up_to_date_banner());
            }
        } else if let Err(e) = flux::llvm::pipeline::link_objects(
            &link_paths,
            &out,
            runtime_lib_dir.as_deref(),
            runtime,
            debug,
            lto_objects.as_deref(),
        ) {
            progress::error(&format!("llvm linker failed: {e}"));
            std::process::exit(1);
        }
        // @KI-380: a binary the user keeps carries its line table with it, for
        // stack traces as well as debuggers. On macOS that means a .dSYM,
        // since otherwise it lives in object files the cache may remove.
        // `flux run` links the same file and skips this to start sooner, so a
        // build may find it missing.
        let kept = request.output.emit_binary
            || request.output.build_only
            || request.output.output_path.is_some();
        if kept && !flux::llvm::pipeline::dsym_path(&out).exists() {
            flux::llvm::pipeline::write_debug_symbols(&out);
        }
        if !binary_up_to_date && !request.cache.no_cache {
            if let Some(parent) = stamp_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&stamp_path, &stamp);
        }
        drop(linking);
        let link_ms = link_start.elapsed().as_secs_f64() * 1000.0;
        if request.runtime.verbose {
            eprintln!(
                "[lir→llvm] frontend: {frontend_ms:.1}ms, modules: {native_modules_ms:.1}ms, support: {support_ms:.1}ms, archive: {archive_ms:.1}ms, link: {link_ms:.1}ms"
            );
        }

        print_pass_times();
        progress::finish();
        if request.output.emit_binary || request.output.build_only {
            progress::wrote(&out);
            return;
        }
        progress::running(&out);

        let exec_start = Instant::now();
        let fiber_trace = std::env::var("FLUX_FIBER_TRACE").ok();
        // `-o app` names a file here, not a command to look up on PATH.
        let runnable =
            if out.is_relative() { std::path::Path::new(".").join(&out) } else { out.clone() };
        let mut native_cmd = std::process::Command::new(&runnable);
        // Forward the program's own arguments (everything the driver saw
        // after `--`). The child is a separate process, so argv[0] would
        // otherwise be the cache path of the compiled binary; arg0 is
        // overridden to the script path so `Env.args()` reads the same on
        // both backends.
        let argv = crate::vm::program_args_snapshot();
        if let Some((script, rest)) = argv.split_first() {
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt as _;
                native_cmd.arg0(script);
            }
            // `arg0` is a Unix extension. Windows fixes the child's argv[0] at
            // spawn, so the override above cannot run there and the script path
            // has no consumer — which also means `Env.args()` still reads the
            // cache path on the native backend on Windows, where the VM reads
            // the script. Binding it away keeps the gate's `-D warnings` clean
            // without hiding that the divergence is unaddressed.
            #[cfg(not(unix))]
            let _ = script;
            native_cmd.args(rest);
        }
        native_cmd.stdout(std::process::Stdio::inherit());
        if fiber_trace.as_deref() == Some("1") {
            // Inherit stderr so trace events written by the child binary appear
            // directly on the terminal. Error output will also be visible but
            // cannot be captured for render_runtime_error post-processing.
            native_cmd.stderr(std::process::Stdio::inherit());
        } else {
            native_cmd.stderr(std::process::Stdio::piped());
        }
        if let Some(val) = fiber_trace {
            native_cmd.env("FLUX_FIBER_TRACE", val);
        }
        if let Some((key, tape)) = crate::driver::replay_session::native_child_env() {
            native_cmd.env(key, tape);
            // This driver renders the program's tape errors itself.
            native_cmd.env(flux::runtime::replay::native_abi::WIRE_ENV, "1");
        }
        // Read by the debug heap at exit: one runtime build serves both
        // `--debug-heap` and `--leak-check`.
        if request.output.leak_check {
            native_cmd.env("FLUX_LEAK_CHECK", "1");
        } else {
            native_cmd.env_remove("FLUX_LEAK_CHECK");
        }
        match native_cmd.spawn() {
            Ok(child) => {
                let output = match child.wait_with_output() {
                    Ok(output) => output,
                    Err(e) => {
                        eprintln!("failed to wait for native program {}: {e}", out.display());
                        return;
                    }
                };

                let exit_code = output.status.code().unwrap_or(1);
                let execute_ms = exec_start.elapsed().as_secs_f64() * 1000.0;
                let child_stderr = String::from_utf8_lossy(&output.stderr);
                crate::driver::replay_session::check_native_recording();
                if exit_code != 0
                    && let Some(tape_error) =
                        flux::runtime::replay::TapeError::from_stderr(&child_stderr)
                {
                    // The tape stopped the program: everything else it wrote to
                    // stderr first, then the tape's diagnostic.
                    for line in child_stderr.lines() {
                        if !line.starts_with(flux::runtime::replay::error::NATIVE_WIRE_PREFIX) {
                            eprintln!("{line}");
                        }
                    }
                    crate::driver::replay_session::report(&tape_error, request.program.path);
                    std::process::exit(exit_code);
                }
                // A program that ends normally has its stderr dropped; the
                // debug heap's counts are the one line asked for by name.
                if exit_code == 0 && heap_stats_wanted() {
                    for line in child_stderr.lines().filter(|line| line.starts_with("heap: ")) {
                        eprintln!("{line}");
                    }
                }
                if exit_code != 0 {
                    if let Some(rendered) = if request.report.render_runtime_error {
                        render_native_runtime_error(request.program.path, &child_stderr)
                    } else {
                        None
                    } {
                        eprint!("{rendered}");
                    } else if !child_stderr.is_empty() {
                        eprint!("{child_stderr}");
                    } else {
                        eprintln!("{}", native_exit_summary(&output.status));
                    }
                }
                if request.runtime.show_stats || request.output.stats_json_path.is_some() {
                    let compile_ms =
                        request.program.compile_start.elapsed().as_secs_f64() * 1000.0 - execute_ms;
                    let stats = RunStats {
                        compile: CompileStats {
                            parse_ms: Some(request.program.parse_ms),
                            compile_ms: Some(compile_ms),
                            compile_backend: Some(request.report.compile_backend_label),
                            cached: false,
                            module_count: Some(request.program.module_count),
                            cached_module_count: None,
                            compiled_module_count: None,
                        },
                        execute: ExecuteStats {
                            execute_ms,
                            execute_backend: request.report.execute_backend_label,
                        },
                        artifacts: ArtifactStats {
                            source_lines: total_graph_source_lines(request.program.graph),
                            globals_count: None,
                            functions_count: None,
                            instruction_bytes: None,
                        },
                    };
                    if request.runtime.show_stats {
                        print_stats(&stats);
                    }
                    // The steps timed above for `--verbose`, in place of one
                    // compile time, so a diff shows which of them moved.
                    if let Some(path) = &request.output.stats_json_path {
                        let phases = [
                            Phase { name: "parse", ms: request.program.parse_ms },
                            Phase { name: "frontend", ms: frontend_ms },
                            Phase { name: "llvm_modules", ms: native_modules_ms },
                            Phase { name: "support", ms: support_ms },
                            Phase { name: "archive", ms: archive_ms },
                            Phase { name: "link", ms: link_ms },
                            Phase { name: "execute", ms: execute_ms },
                        ];
                        write_stats_json(path, request.program.path, &stats, &phases);
                    }
                }
                // A binary written with `-o` is the user's to keep. On Windows
                // the linker wrote `out` with `.exe` added, and a PDB beside it.
                if request.output.output_path.is_none()
                    && (request.cache.no_cache || request.output.emit_binary)
                {
                    let _ = std::fs::remove_file(flux::llvm::pipeline::linked_exe_path(&out));
                    let _ = std::fs::remove_file(flux::llvm::pipeline::pdb_path(&out));
                }
                if exit_code != 0 {
                    std::process::exit(exit_code);
                }
            }
            Err(e) => {
                eprintln!("llvm execution failed: {e}");
                std::process::exit(1);
            }
        }
    }

    #[cfg(not(feature = "llvm"))]
    {
        let _ = request;
    }
}

#[cfg(feature = "llvm")]
/// A unique scratch output directory for uncached native runs, **inside the project
/// build tree** (`<cache_root>/native/scratch/…`) rather than the system temp dir.
/// A freshly-built, unsigned executable launched from `%TEMP%` is a heavily-weighted
/// malware-dropper heuristic that makes Windows Defender flag native builds
/// (`Trojan:Win32/Wacatac.B!ml`); building under the project avoids that signal.
fn native_temp_dir(cache_layout: &crate::shared::cache_paths::CacheLayout) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    cache_layout.native_dir().join("scratch").join(format!("flux_native_{pid}_{counter}"))
}

#[cfg(all(test, feature = "llvm"))]
mod tests {
    use super::total_graph_source_lines;
    use crate::syntax::{lexer::Lexer, module_graph::ModuleGraph, parser::Parser};

    #[test]
    fn total_graph_source_lines_counts_reachable_module_sources() {
        let safe_name = std::thread::current()
            .name()
            .unwrap_or("test")
            .replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        let temp = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-scratch")
            .join(format!("flux_native_line_count_{}_{}", std::process::id(), safe_name));
        std::fs::create_dir_all(&temp).expect("create temp dir");
        let first = temp.join("Main.flx");
        std::fs::write(&first, "fn main = 1\nfn next = 2\n").expect("write first");

        let source = std::fs::read_to_string(&first).expect("read first");
        let mut parser = Parser::new(Lexer::new(&source));
        let program = parser.parse_program();
        let interner = parser.take_interner();
        let graph = ModuleGraph::build_with_entry_and_roots(&first, &program, interner, &[]).graph;

        assert_eq!(total_graph_source_lines(&graph), 2);
        let _ = std::fs::remove_file(&first);
        let _ = std::fs::remove_dir(&temp);
    }
}
