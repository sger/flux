//! Subprocess execution for parity ways.
//!
//! Each way invokes a pre-built flux binary with the appropriate flags
//! and captures stdout, stderr, and exit code.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::bytecode::bytecode_cache::{BytecodeCache, hash_bytes, hash_cache_key};
use crate::compiler::module_interface::compute_semantic_config_hash;
use crate::shared::cache_paths;

use super::normalize::{
    normalize, normalize_aether_dump, normalize_cfg_dump, normalize_core_dump, normalize_lir_dump,
    normalize_repr_dump, normalize_stderr,
};
use super::{
    BackendId, CacheFileKind, CacheFileState, CacheObservation, DebugArtifacts, ExitKind,
    LeakReport, RunResult, SurfaceArtifact, Way,
};

/// Default timeout per way per fixture.
pub const DEFAULT_TIMEOUT_SECS: u64 = 20;

/// Outcome of the `--compile` pre-pass on a single fixture+backend.
pub struct CompileOutcome {
    pub success: bool,
    pub exit_code: i32,
    pub stderr: String,
}

/// Compile a fixture (populate caches) without collecting output for parity.
///
/// Used by `--compile`: runs the fixture with cache enabled so that downstream
/// parity ways can reuse the cached artifacts. Returns success/failure so the
/// caller can bail before the parity phase if any fixture fails to compile.
///
/// Note: this still executes the program (Flux does not currently expose a
/// `--check-only` mode). The exit code tells us whether compilation + run
/// succeeded; cache artifacts are the side effect we want.
pub fn compile_fixture(
    vm_binary: &Path,
    llvm_binary: &Path,
    file: &Path,
    way: Way,
    extra_args: &[String],
    timeout: Duration,
) -> CompileOutcome {
    let compile_timeout = std::cmp::max(timeout, Duration::from_secs(DEFAULT_TIMEOUT_SECS * 4));
    let cache_dir = parity_cache_dir(file, way.base_way());
    // Clear cache before each fixture to avoid cross-fixture contamination
    // (native caches share `target/flux/native/` and can produce incompatible
    // exports across fixtures with different module usage shapes).
    clear_cache_files(file, extra_args, &cache_dir);
    let (bin, mut args) = build_way_args(vm_binary, llvm_binary, way.base_way());
    args.push("--cache-dir".to_string());
    args.push(cache_dir.to_string_lossy().into_owned());
    // Do NOT pass --no-cache: we want cache artifacts populated.
    args.push(file.to_string_lossy().into_owned());
    args.extend_from_slice(extra_args);

    if !bin.exists() {
        return CompileOutcome {
            success: false,
            exit_code: -1,
            stderr: format!("binary not found: {}", bin.display()),
        };
    }

    match spawn_with_timeout(bin, &args, compile_timeout) {
        SpawnResult::Completed { exit_code, stderr, .. } => {
            CompileOutcome { success: exit_code == 0, exit_code, stderr }
        }
        SpawnResult::Timeout => CompileOutcome {
            success: false,
            exit_code: -1,
            stderr: format!("timed out after {}s", compile_timeout.as_secs()),
        },
        SpawnResult::SpawnError(err) => {
            CompileOutcome { success: false, exit_code: -1, stderr: err }
        }
    }
}

/// Run a single fixture under a single way.
///
/// The caller must provide paths to pre-built binaries:
/// - `vm_binary`: the flux binary built without native features
/// - `llvm_binary`: the flux binary built with `--features llvm`
///
/// For cached ways (`vm_cached`, `llvm_cached`): clears cache, runs once to
/// warm it, then runs again with cache enabled and returns the cached run.
pub fn run_way(
    vm_binary: &Path,
    llvm_binary: &Path,
    file: &Path,
    way: Way,
    extra_args: &[String],
    timeout: Duration,
) -> RunResult {
    if way.is_cached() {
        return run_cached_way(vm_binary, llvm_binary, file, way, extra_args, timeout);
    }
    if way.is_debug() {
        return super::debug::run_debug_way(vm_binary, llvm_binary, file, way, extra_args, timeout);
    }

    let cache_dir = parity_cache_dir(file, way.base_way());
    let (binary, mut args) = build_way_args(vm_binary, llvm_binary, way);

    // Always disable cache for fresh parity checks
    args.push("--no-cache".to_string());
    args.push("--cache-dir".to_string());
    args.push(cache_dir.to_string_lossy().into_owned());
    args.push(file.to_string_lossy().into_owned());
    args.extend_from_slice(extra_args);

    if !binary.exists() {
        return make_tool_failure(way, &format!("binary not found: {}", binary.display()));
    }

    // Clear stale bytecode cache
    clear_cache_files(file, extra_args, &cache_dir);

    execute_and_collect(binary, &args, way, timeout)
}

/// Run a cached way: warm the cache, then execute with cache enabled.
fn run_cached_way(
    vm_binary: &Path,
    llvm_binary: &Path,
    file: &Path,
    way: Way,
    extra_args: &[String],
    timeout: Duration,
) -> RunResult {
    let base_way = way.base_way();
    let cache_dir = parity_cache_dir(file, base_way);
    let (binary, mut warm_args) = build_way_args(vm_binary, llvm_binary, base_way);

    if !binary.exists() {
        return make_tool_failure(way, &format!("binary not found: {}", binary.display()));
    }

    // Step 1: Clear all cache files
    clear_cache_files(file, extra_args, &cache_dir);

    // Step 2: Warming run (with cache enabled, so it writes cache files)
    warm_args.push("--cache-dir".to_string());
    warm_args.push(cache_dir.to_string_lossy().into_owned());
    warm_args.push(file.to_string_lossy().into_owned());
    warm_args.extend_from_slice(extra_args);
    let _ = spawn_with_timeout(binary, &warm_args, timeout);

    // Step 3: Observe cache files created by the warming run
    let cache_after_warm = observe_cache_files(file, extra_args, &cache_dir);

    // Step 4: Cached run (with cache enabled, so it reads cache files)
    let (_, mut cached_args) = build_way_args(vm_binary, llvm_binary, base_way);
    cached_args.push("--cache-dir".to_string());
    cached_args.push(cache_dir.to_string_lossy().into_owned());
    cached_args.push(file.to_string_lossy().into_owned());
    cached_args.extend_from_slice(extra_args);

    let mut result = execute_and_collect(binary, &cached_args, way, timeout);

    // Step 5: Observe cache files after the cached run
    let cache_after_cached = observe_cache_files(file, extra_args, &cache_dir);

    // Merge observations: warming creates, cached run should find them
    let mut observations = Vec::new();
    for obs in cache_after_warm {
        observations.push(CacheObservation {
            path: obs.path,
            kind: obs.kind,
            state: CacheFileState::Created,
        });
    }
    for obs in cache_after_cached {
        // Only report as Existed if it was also in the warm set
        if observations.iter().any(|o| o.path == obs.path) {
            // Already recorded as Created — this confirms cache hit
        } else {
            observations.push(obs);
        }
    }
    result.cache_observations = observations;

    // Step 6: Clean up cache files
    clear_cache_files(file, extra_args, &cache_dir);

    result
}

fn build_way_args<'a>(
    vm_binary: &'a Path,
    llvm_binary: &'a Path,
    way: Way,
) -> (&'a Path, Vec<String>) {
    let mut args = Vec::new();
    if way.backend_id() == BackendId::Llvm {
        args.push("--native".to_string());
    }
    args.extend(mode_args(way));
    if way == Way::LlvmG {
        args.push("-g".to_string());
    }
    // A run flag, not a compile mode: dumps never take it.
    if way.is_heap() {
        args.push("--leak-check".to_string());
    }
    (binary_for(vm_binary, llvm_binary, way), args)
}

/// The binary that runs `way`: the native one for every LLVM way.
fn binary_for<'a>(vm_binary: &'a Path, llvm_binary: &'a Path, way: Way) -> &'a Path {
    match way.backend_id() {
        BackendId::Vm => vm_binary,
        BackendId::Llvm => llvm_binary,
    }
}

/// The compile-mode flags `way` adds: `--strict` for a strict way,
/// `--optimize` for an opt way, and `--optimize --verify-each` for a checked
/// way. A dump captured for the way passes them too, so it shows what that
/// way compiled.
fn mode_args(way: Way) -> Vec<String> {
    let mut args = Vec::new();
    if way.is_strict() {
        args.push("--strict".to_string());
    }
    if way.is_opt() || way.is_verify() {
        args.push("--optimize".to_string());
    }
    if way == Way::LlvmLto {
        args.push("--lto".to_string());
    }
    if way.is_verify() {
        args.push("--verify-each".to_string());
    }
    args
}

fn make_tool_failure(way: Way, msg: &str) -> RunResult {
    RunResult {
        way,
        exit_kind: ExitKind::ToolFailure,
        exit_code: -1,
        stdout: String::new(),
        stderr: msg.to_string(),
        normalized_stdout: String::new(),
        normalized_stderr: msg.to_string(),
        cache_observations: vec![],
        leak: None,
    }
}

/// The exit code the debug heap uses after a leak report (`FLUX_EXIT_LEAK`
/// in `runtime/c/flux_rt.h`).
const LEAK_EXIT_CODE: i32 = 3;

/// Takes the debug heap's leak report off the end of a heap way's stderr:
/// the report, and stderr without it. A run that leaks but otherwise did
/// what it should then reads as the success it was, and compares equal to
/// the plain build; the leak is counted on its own.
fn split_leak_report(exit_code: i32, stderr: &str) -> Option<(LeakReport, String)> {
    if exit_code != LEAK_EXIT_CODE {
        return None;
    }
    let start = stderr
        .match_indices("leak: ")
        .map(|(index, _)| index)
        .filter(|&index| index == 0 || stderr.as_bytes()[index - 1] == b'\n')
        .last()?;
    let report = &stderr[start..];
    let mut lines = report.lines();
    let blocks = lines
        .next()?
        .strip_prefix("leak: ")?
        .split_once(' ')
        .filter(|(_, rest)| rest.ends_with("still live at exit"))?
        .0
        .parse()
        .ok()?;
    let first_site = lines.next().map(str::trim).unwrap_or_default().to_string();
    Some((LeakReport { blocks, first_site }, stderr[..start].to_string()))
}

fn execute_and_collect(binary: &Path, args: &[String], way: Way, timeout: Duration) -> RunResult {
    let result = spawn_with_timeout(binary, args, timeout);

    match result {
        SpawnResult::Completed { exit_code, stdout, stderr } => {
            let (leak, exit_code, stderr) = match split_leak_report(exit_code, &stderr) {
                Some((report, rest)) if way.is_heap() => (Some(report), 0, rest),
                _ => (None, exit_code, stderr),
            };
            let exit_kind = classify_exit(exit_code, &stderr);
            let normalized_stdout = normalize(&stdout);
            let normalized_stderr = normalize_stderr(&stderr);
            RunResult {
                way,
                exit_kind,
                exit_code,
                stdout,
                stderr,
                normalized_stdout,
                normalized_stderr,
                cache_observations: vec![],
                leak,
            }
        }
        SpawnResult::Timeout => RunResult {
            way,
            exit_kind: ExitKind::Timeout,
            exit_code: -1,
            stdout: String::new(),
            stderr: format!("timed out after {}s", timeout.as_secs()),
            normalized_stdout: String::new(),
            normalized_stderr: format!("timed out after {}s", timeout.as_secs()),
            cache_observations: vec![],
            leak: None,
        },
        SpawnResult::SpawnError(err) => RunResult {
            way,
            exit_kind: ExitKind::ToolFailure,
            exit_code: -1,
            stdout: String::new(),
            stderr: err.clone(),
            normalized_stdout: String::new(),
            normalized_stderr: err,
            cache_observations: vec![],
            leak: None,
        },
    }
}

// ── Cache file management ──────────────────────────────────────────────────

/// Every folder of a cache that holds module artifacts.
fn artifact_dirs(root: &Path) -> Vec<PathBuf> {
    let interfaces = std::fs::read_dir(cache_paths::all_interfaces_dir(root));
    let mut dirs: Vec<PathBuf> =
        interfaces.into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    dirs.extend(
        ["vm", cache_paths::NATIVE_DIR, cache_paths::NATIVE_LTO_DIR].map(|dir| root.join(dir)),
    );
    dirs
}

/// Clear all known cache files for a fixture.
fn clear_cache_files(file: &Path, extra_args: &[String], cache_dir: &Path) {
    let root = cache_paths::resolve_cache_root(file, Some(cache_dir));
    for dir in artifact_dirs(&root) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }
    let (bytecode_key, _, _) = cache_keys_for_fixture(file, extra_args);
    let bytecode_cache = BytecodeCache::new(&root);
    let bytecode_path = bytecode_cache.cache_path(file, &bytecode_key);
    if bytecode_path.exists() {
        let _ = std::fs::remove_file(bytecode_path);
    }
}

/// Observe which cache files exist for a fixture.
fn observe_cache_files(
    file: &Path,
    extra_args: &[String],
    cache_dir: &Path,
) -> Vec<CacheObservation> {
    let mut obs = Vec::new();
    let (bytecode_key, _, _) = cache_keys_for_fixture(file, extra_args);
    let root = cache_paths::resolve_cache_root(file, Some(cache_dir));
    let bytecode_cache = BytecodeCache::new(&root);

    let fxc = bytecode_cache.cache_path(file, &bytecode_key);
    if fxc.exists() {
        obs.push(CacheObservation {
            path: fxc,
            kind: CacheFileKind::Bytecode,
            state: CacheFileState::Existed,
        });
    }

    for dir in artifact_dirs(&root) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(kind) = classify_cache_observation(&path) else {
                    continue;
                };
                obs.push(CacheObservation { path, kind, state: CacheFileState::Existed });
            }
        }
    }

    obs.sort_by(|left, right| left.path.cmp(&right.path));
    obs
}

/// [`run_way`] with `flux --metrics` (0190 §12): the run, and the counts it
/// wrote, keyed by name. A run that wrote none, such as one that does not
/// compile, gives no counts.
pub fn run_way_counted(
    vm_binary: &Path,
    llvm_binary: &Path,
    file: &Path,
    way: Way,
    extra_args: &[String],
    timeout: Duration,
) -> (RunResult, Option<std::collections::BTreeMap<String, u64>>) {
    let cache_dir = parity_cache_dir(file, way);
    let _ = std::fs::create_dir_all(&cache_dir);
    let metrics = cache_dir.join(format!("metrics_{way}.tsv"));
    let _ = std::fs::remove_file(&metrics);
    // Ahead of the fixture's own arguments, which may end in `--` and the
    // program's.
    let mut args = vec!["--metrics".to_string(), metrics.to_string_lossy().into_owned()];
    args.extend_from_slice(extra_args);
    let result = run_way(vm_binary, llvm_binary, file, way, &args, timeout);
    let counts = std::fs::read_to_string(&metrics).ok().map(|text| parse_metrics(&text));
    (result, counts)
}

/// The `--metrics` counts of a VM run of `file` (0190 §15), keyed by name.
/// The program runs as on the `vm` way; a run that fails gives its stderr.
pub fn capture_metrics(
    vm_binary: &Path,
    file: &Path,
    extra_args: &[String],
    timeout: Duration,
) -> Result<std::collections::BTreeMap<String, u64>, String> {
    let cache_dir = parity_cache_dir(file, Way::Vm);
    let _ = std::fs::create_dir_all(&cache_dir);
    let metrics = cache_dir.join("metrics.tsv");
    let _ = std::fs::remove_file(&metrics);
    let mut args = vec![
        "--no-cache".to_string(),
        "--cache-dir".to_string(),
        cache_dir.to_string_lossy().into_owned(),
        "--metrics".to_string(),
        metrics.to_string_lossy().into_owned(),
        file.to_string_lossy().into_owned(),
    ];
    args.extend_from_slice(extra_args);
    match spawn_with_timeout(vm_binary, &args, timeout) {
        SpawnResult::Completed { .. } => {}
        SpawnResult::Timeout => return Err(format!("timed out after {}s", timeout.as_secs())),
        SpawnResult::SpawnError(err) => return Err(err),
    }
    let text = std::fs::read_to_string(&metrics)
        .map_err(|e| format!("no metrics written to {}: {e}", metrics.display()))?;
    Ok(parse_metrics(&text))
}

/// `key<TAB>value` lines; a line that is not one is left out.
fn parse_metrics(text: &str) -> std::collections::BTreeMap<String, u64> {
    text.lines()
        .filter_map(|line| {
            let (key, value) = line.split_once('\t')?;
            Some((key.to_string(), value.trim().parse().ok()?))
        })
        .collect()
}

fn parity_cache_dir(file: &Path, way: Way) -> PathBuf {
    let project_root = cache_paths::find_project_root(file)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let backend = way.backend_id().to_string();
    project_root.join("target").join("parity-cache").join(&backend).join(cache_name(file))
}

/// A cache folder name unique to `file`'s whole path, so fixtures that share a
/// file name in different folders never share a cache, even when run at once.
fn cache_name(file: &Path) -> String {
    file.components()
        .filter_map(|part| match part {
            std::path::Component::Normal(name) => Some(name.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("__")
}

fn cache_keys_for_fixture(file: &Path, extra_args: &[String]) -> ([u8; 32], [u8; 32], [u8; 32]) {
    let source = std::fs::read(file).unwrap_or_default();
    let source_hash = hash_bytes(&source);
    let roots_hash = hash_bytes(roots_marker(file, extra_args).as_bytes());
    let semantic_config_hash = compute_semantic_config_hash(false, false);
    let bytecode_key =
        hash_cache_key(&hash_cache_key(&source_hash, &roots_hash), &semantic_config_hash);
    let module_key = hash_cache_key(&source_hash, &semantic_config_hash);
    let native_key = hash_cache_key(&source_hash, &semantic_config_hash);
    (bytecode_key, module_key, native_key)
}

fn roots_marker(file: &Path, extra_args: &[String]) -> String {
    let mut roots = Vec::new();
    if let Some(parent) = file.parent() {
        roots.push(parent.to_path_buf());
    }

    for default_root in ["src", "lib"] {
        let path = Path::new(default_root);
        if path.exists() {
            roots.push(path.to_path_buf());
        }
    }

    let mut i = 0;
    while i < extra_args.len() {
        let arg = &extra_args[i];
        if arg == "--root" {
            if let Some(value) = extra_args.get(i + 1) {
                roots.push(Path::new(value).to_path_buf());
                i += 2;
                continue;
            }
        } else if let Some(value) = arg.strip_prefix("--root=") {
            roots.push(Path::new(value).to_path_buf());
        }
        i += 1;
    }

    roots.into_iter().map(|root| root.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n")
}

fn classify_cache_observation(path: &Path) -> Option<CacheFileKind> {
    let file_name = path.file_name()?.to_string_lossy();
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("flxi") => Some(CacheFileKind::Interface),
        Some("fxm") => Some(CacheFileKind::Module),
        Some("fno") => Some(CacheFileKind::NativeMetadata),
        Some("o") | Some("obj") if file_name.starts_with("flux_support_") => {
            Some(CacheFileKind::NativeSupport)
        }
        Some("o") | Some("obj") => Some(CacheFileKind::NativeObject),
        _ => None,
    }
}

/// Why a native debug way could not run at all (lldb is missing, say), which
/// skips the fixture. A native compile failure is not a skip: it is a `Crash`
/// or a diagnostic, and is compared like any other result.
pub fn is_native_skip(result: &RunResult) -> Option<String> {
    if result.way.backend_id() != BackendId::Llvm {
        return None;
    }
    result
        .stderr
        .lines()
        .find(|line| line.contains(super::debug::NATIVE_DEBUG_SKIPPED))
        .map(str::to_string)
}

/// Capture `--dump-core` output for a fixture under a given way.
///
/// Returns `DebugArtifacts` with the Core IR dump. Both VM and LLVM binaries
/// share the same frontend, so in theory the dump should be identical — but
/// capturing per-way lets us detect if binary differences affect lowering.
pub fn capture_dump_core(
    vm_binary: &Path,
    llvm_binary: &Path,
    file: &Path,
    way: Way,
    extra_args: &[String],
    timeout: Duration,
) -> DebugArtifacts {
    let binary = binary_for(vm_binary, llvm_binary, way);

    if !binary.exists() {
        return DebugArtifacts::default();
    }

    let mut args = vec![
        "--dump-core".to_string(),
        "--no-cache".to_string(),
        file.to_string_lossy().into_owned(),
    ];
    if way.is_opt() {
        args.push("--optimize".to_string());
    }
    args.extend_from_slice(extra_args);

    let result = spawn_with_timeout(binary, &args, timeout);

    match result {
        SpawnResult::Completed { stdout, .. } => {
            let normalized = normalize_core_dump(&stdout);
            DebugArtifacts {
                core: SurfaceArtifact::from_raw(stdout, normalized),
                ..Default::default()
            }
        }
        _ => DebugArtifacts::default(),
    }
}

/// Capture `--dump-aether=debug` output for a fixture under a given way.
///
/// Returns `DebugArtifacts` with the Aether debug report containing
/// per-function borrow signatures, call modes, and dup/drop/reuse details.
pub fn capture_dump_aether(
    vm_binary: &Path,
    llvm_binary: &Path,
    file: &Path,
    way: Way,
    extra_args: &[String],
    timeout: Duration,
) -> DebugArtifacts {
    let binary = binary_for(vm_binary, llvm_binary, way);

    if !binary.exists() {
        return DebugArtifacts::default();
    }

    let mut args = vec![
        "--dump-aether=debug".to_string(),
        "--no-cache".to_string(),
        file.to_string_lossy().into_owned(),
    ];
    if way.is_opt() {
        args.push("--optimize".to_string());
    }
    args.extend_from_slice(extra_args);

    let result = spawn_with_timeout(binary, &args, timeout);

    match result {
        SpawnResult::Completed { stdout, .. } => {
            let normalized = normalize_aether_dump(&stdout);
            DebugArtifacts {
                aether: SurfaceArtifact::from_raw(stdout, normalized),
                ..Default::default()
            }
        }
        _ => DebugArtifacts::default(),
    }
}

/// Capture `--dump-repr` output for a fixture under a given way.
///
/// This dump is intentionally backend-agnostic: both binaries should report
/// the same runtime representation contract even though they enforce it via
/// different implementations.
pub fn capture_dump_repr(
    vm_binary: &Path,
    llvm_binary: &Path,
    file: &Path,
    way: Way,
    extra_args: &[String],
    timeout: Duration,
) -> DebugArtifacts {
    let binary = binary_for(vm_binary, llvm_binary, way);

    if !binary.exists() {
        return DebugArtifacts::default();
    }

    let mut args = vec![
        "--dump-repr".to_string(),
        "--no-cache".to_string(),
        file.to_string_lossy().into_owned(),
    ];
    if way.backend_id() == BackendId::Llvm {
        args.push("--native".to_string());
    }
    args.extend(mode_args(way));
    args.extend_from_slice(extra_args);

    let result = spawn_with_timeout(binary, &args, timeout);

    match result {
        SpawnResult::Completed { stdout, .. } => {
            let normalized = normalize_repr_dump(&stdout);
            DebugArtifacts {
                repr: SurfaceArtifact::from_raw(stdout, normalized),
                ..Default::default()
            }
        }
        _ => DebugArtifacts::default(),
    }
}

pub fn capture_dump_cfg(
    vm_binary: &Path,
    _llvm_binary: &Path,
    file: &Path,
    way: Way,
    extra_args: &[String],
    timeout: Duration,
) -> DebugArtifacts {
    if way.backend_id() != BackendId::Vm || !vm_binary.exists() {
        return DebugArtifacts::default();
    }
    let mut args = vec![
        "--dump-cfg".to_string(),
        "--no-cache".to_string(),
        file.to_string_lossy().into_owned(),
    ];
    args.extend(mode_args(way));
    args.extend_from_slice(extra_args);

    match spawn_with_timeout(vm_binary, &args, timeout) {
        SpawnResult::Completed { stdout, .. } => DebugArtifacts {
            backend_ir: vec![(
                BackendId::Vm,
                SurfaceArtifact::from_raw(stdout.clone(), normalize_cfg_dump(&stdout)),
            )],
            ..Default::default()
        },
        _ => DebugArtifacts::default(),
    }
}

pub fn capture_dump_lir(
    _vm_binary: &Path,
    llvm_binary: &Path,
    file: &Path,
    way: Way,
    extra_args: &[String],
    timeout: Duration,
) -> DebugArtifacts {
    if way.backend_id() != BackendId::Llvm || !llvm_binary.exists() {
        return DebugArtifacts::default();
    }
    let mut args = vec![
        "--dump-lir".to_string(),
        "--native".to_string(),
        "--no-cache".to_string(),
        file.to_string_lossy().into_owned(),
    ];
    args.extend(mode_args(way));
    args.extend_from_slice(extra_args);

    match spawn_with_timeout(llvm_binary, &args, timeout) {
        SpawnResult::Completed { stdout, .. } => DebugArtifacts {
            backend_ir: vec![(
                BackendId::Llvm,
                SurfaceArtifact::from_raw(stdout.clone(), normalize_lir_dump(&stdout)),
            )],
            ..Default::default()
        },
        _ => DebugArtifacts::default(),
    }
}

// ── Subprocess management ──────────────────────────────────────────────────

enum SpawnResult {
    Completed { exit_code: i32, stdout: String, stderr: String },
    Timeout,
    SpawnError(String),
}

fn spawn_with_timeout(binary: &Path, args: &[String], timeout: Duration) -> SpawnResult {
    let mut child = match Command::new(binary)
        .args(args)
        .env("NO_COLOR", "1")
        // A fixture that reads stdin must not wait on the terminal.
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return SpawnResult::SpawnError(format!("failed to spawn: {e}")),
    };

    // @KI-338: read while the child runs. A pipe holds 64 KiB, so a child with
    // more to print waits for a reader, and would never exit.
    let stdout = child.stdout.take().map(read_in_background);
    let stderr = child.stderr.take().map(read_in_background);
    let collect = |reader: Option<JoinHandle<String>>| {
        reader.and_then(|reader| reader.join().ok()).unwrap_or_default()
    };

    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return SpawnResult::Completed {
                    exit_code: status.code().unwrap_or(-1),
                    stdout: collect(stdout),
                    stderr: collect(stderr),
                };
            }
            Ok(None) => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return SpawnResult::Timeout;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return SpawnResult::SpawnError(format!("wait error: {e}")),
        }
    }
}

fn read_in_background(mut pipe: impl std::io::Read + Send + 'static) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut text = String::new();
        pipe.read_to_string(&mut text).ok();
        text
    })
}

// ── Exit classification ────────────────────────────────────────────────────

/// Lowercased stderr text that only a failure of the compiler itself prints.
const CRASH_MARKERS: &[&str] = &[
    "panicked at",
    "internal compiler error",
    "core lint failure",
    "aether verification failed",
    "native lowering failed",
    "native module compilation failed",
    "llvm module pipeline failed",
    "llvm linker failed",
    "llvm execution failed",
    // Generated native code killed by a signal: a segfault is a backend bug,
    // not a runtime error the program raised.
    "native program terminated by signal",
];

/// Whether a run's failure is the compiler's own: a crash marker, an internal
/// error code (E061–E070, E997, E998), or no exit code at all (a signal).
fn is_crash(code: i32, stderr: &str) -> bool {
    if code == -1 {
        return true;
    }
    let lower = stderr.to_lowercase();
    CRASH_MARKERS.iter().any(|marker| lower.contains(marker))
        || error_codes(stderr).any(|n| (61..=70).contains(&n) || n == 997 || n == 998)
}

/// The numbers of every `error[E…]` code in `stderr`.
pub(crate) fn error_codes(stderr: &str) -> impl Iterator<Item = u32> + '_ {
    stderr.match_indices("error[E").filter_map(|(start, _)| {
        let digits: String = stderr[start + 7..].chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    })
}

fn classify_exit(code: i32, stderr: &str) -> ExitKind {
    if code == 0 {
        return ExitKind::Success;
    }
    if is_crash(code, stderr) {
        return ExitKind::Crash;
    }

    let has_runtime_error_code = stderr.lines().any(|line| {
        let Some(start) = line.find("error[E") else {
            return false;
        };
        let rest = &line[start + 7..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse::<u32>().map(|n| (1000..2000).contains(&n)).unwrap_or(false)
    });
    if has_runtime_error_code {
        return ExitKind::RuntimeError;
    }

    // Check for compile-time errors (diagnostics with error codes like E001, E300, etc.)
    let has_compile_error = stderr.lines().any(|line| {
        // Flux diagnostic format: "error[E###]:" or lines containing "error:" from the compiler
        (line.contains("error[E") && line.contains("]:"))
            || line.contains("parse error")
            || line.contains("type error")
    });

    if has_compile_error {
        return ExitKind::CompileError;
    }

    // Check for runtime errors
    let has_runtime_error = stderr.lines().any(|line| {
        line.contains("runtime error")
            || line.contains("stack overflow")
            || line.contains("division by zero")
            || line.contains("panic")
    });

    if has_runtime_error {
        return ExitKind::RuntimeError;
    }

    // Default: treat non-zero exit as runtime error
    ExitKind::RuntimeError
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "  a constructor value (24 bytes) allocated at numbers (leak.flx:6:5)";

    #[test]
    fn metrics_are_read_by_key() {
        let metrics = parse_metrics("aether_allocs\t1\naether_reuses\t3\nnot a metric\n");
        assert_eq!(metrics.get("aether_allocs"), Some(&1));
        assert_eq!(metrics.get("aether_reuses"), Some(&3));
        assert_eq!(metrics.len(), 2);
    }

    /// This test binary's own list of tests stands in for a long dump.
    #[test]
    fn output_longer_than_a_pipe_holds_is_read_ki338() {
        let binary = std::env::current_exe().expect("this test's binary");
        let result = spawn_with_timeout(&binary, &["--list".to_string()], Duration::from_secs(20));
        let SpawnResult::Completed { exit_code, stdout, .. } = result else {
            panic!("the child didn't finish");
        };
        assert_eq!(exit_code, 0);
        assert!(stdout.len() > 64 * 1024, "only {} bytes: too short to fill a pipe", stdout.len());
        assert!(stdout.contains("output_longer_than_a_pipe_holds_is_read_ki338"));
    }

    #[test]
    fn a_leak_report_is_split_off_stderr() {
        let stderr = format!("leak: 3 blocks still live at exit\n{SITE}\n{SITE}\n{SITE}\n");
        let (report, rest) = split_leak_report(3, &stderr).unwrap();
        assert_eq!(report, LeakReport { blocks: 3, first_site: SITE.trim().to_string() });
        assert_eq!(rest, "");
    }

    #[test]
    fn a_leak_report_after_program_stderr_keeps_that_stderr() {
        let stderr = format!("warning: x\nleak: 1 block still live at exit\n{SITE}\n");
        let (report, rest) = split_leak_report(3, &stderr).unwrap();
        assert_eq!(report.blocks, 1);
        assert_eq!(rest, "warning: x\n");
    }

    #[test]
    fn a_long_leak_report_counts_every_block() {
        let sites = format!("{SITE}\n").repeat(10);
        let stderr = format!("leak: 12 blocks still live at exit\n{sites}  and 2 more\n");
        assert_eq!(split_leak_report(3, &stderr).unwrap().0.blocks, 12);
    }

    #[test]
    fn only_a_leak_exit_with_a_report_is_split() {
        let report = format!("leak: 3 blocks still live at exit\n{SITE}\n");
        assert_eq!(split_leak_report(1, &report), None);
        assert_eq!(split_leak_report(3, "error: something else\n"), None);
        // A program that prints "leak: " itself is not a report.
        assert_eq!(split_leak_report(3, "leak: the tap\n"), None);
    }

    #[test]
    fn a_compiler_failure_is_a_crash_and_a_program_failure_is_not() {
        let crashes = [
            (101, "thread 'main' panicked at src/lir/lower.rs:1685:9:\nunbound binder"),
            (1, "error[E063]: INTERNAL COMPILER ERROR\n"),
            (1, "error[E998]: Core lint failure after `simplification`"),
            (1, "error[E997]: IR Verification Failed\nThe CFG IR is invalid after `local_cse`"),
            (1, "error[E999]: Aether Verification Failed\n"),
            (1, "native lowering failed for main.flx: oops"),
            (1, "llvm module pipeline failed: verifier"),
            (1, "native program terminated by signal 11 (SIGSEGV): invalid memory access"),
            (-1, ""),
        ];
        for (code, stderr) in crashes {
            assert_eq!(classify_exit(code, stderr), ExitKind::Crash, "{stderr:?}");
        }
        assert_eq!(classify_exit(1, "error[E1009]: panic: boom"), ExitKind::RuntimeError);
        assert_eq!(
            classify_exit(1, "error[E999]: FBIP NOT PROVABLE\n`f` is not yet provable"),
            ExitKind::CompileError
        );
        assert_eq!(classify_exit(1, "error[E300]: type mismatch"), ExitKind::CompileError);
        assert_eq!(classify_exit(0, "warning: unused"), ExitKind::Success);
    }

    #[test]
    fn fixtures_with_the_same_name_get_different_caches() {
        let a = cache_name(Path::new("tests/programs/Modules/Math.flx"));
        let b = cache_name(Path::new("tests/fixtures/modules/Math.flx"));
        assert_ne!(a, b);
        assert_eq!(a, "tests__programs__Modules__Math.flx");
        assert_eq!(cache_name(Path::new("./tests/programs/Modules/Math.flx")), a);
    }
}
