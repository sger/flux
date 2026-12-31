//! Pipeline orchestration: `.ll` → `opt` → `llc` → `cc` → native binary.
//!
//! Invokes external LLVM tools as subprocesses.  The pipeline produces
//! self-contained binaries that link against `libflux_rt.a` (the C runtime
//! from `runtime/c/`).

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

static NEXT_NATIVE_BUILD_ID: AtomicUsize = AtomicUsize::new(0);
static TOOLCHAIN_INFO_CACHE: OnceLock<String> = OnceLock::new();
static RUST_STATICLIB: OnceLock<Option<PathBuf>> = OnceLock::new();
static CC_VERSION: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();

/// Errors from external tool invocation.
#[derive(Debug)]
pub enum PipelineError {
    /// An external tool was not found on PATH.
    ToolNotFound { tool: &'static str, detail: String },
    /// An external tool exited with a non-zero status.
    ToolFailed { tool: &'static str, exit_code: Option<i32>, stderr: String },
    /// I/O error (e.g., writing the `.ll` file).
    Io(std::io::Error),
}

impl fmt::Display for PipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PipelineError::ToolNotFound { tool, detail } => {
                write!(f, "{tool} not found: {detail}")
            }
            PipelineError::ToolFailed { tool, exit_code, stderr } => {
                write!(
                    f,
                    "{tool} failed (exit {}): {}",
                    exit_code.map(|c| c.to_string()).unwrap_or_else(|| "signal".into()),
                    stderr.trim()
                )
            }
            PipelineError::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl From<std::io::Error> for PipelineError {
    fn from(e: std::io::Error) -> Self {
        PipelineError::Io(e)
    }
}

/// Configuration for the pipeline.
pub struct PipelineConfig {
    /// LLVM IR text (the `.ll` content).
    pub ll_text: String,
    /// Optimization level (0–3).
    pub opt_level: u32,
    /// Output path for the final binary (if `emit_binary` is true).
    pub output_path: Option<PathBuf>,
    /// Path to the Flux C runtime library directory.
    pub runtime_lib_dir: Option<PathBuf>,
}

/// Result of running the pipeline.
pub enum PipelineResult {
    /// LLVM IR was written to a file.
    EmittedLlvm { path: PathBuf },
    /// A native binary was produced.
    EmittedBinary { path: PathBuf },
    /// The program was executed in-place (compiled + ran + cleaned up).
    Executed { exit_code: i32 },
}

/// Write LLVM IR to a `.ll` file.
pub fn emit_llvm_ir(ll_text: &str, output: &Path) -> Result<(), PipelineError> {
    let mut file = std::fs::File::create(output)?;
    file.write_all(ll_text.as_bytes())?;
    Ok(())
}

/// Run `opt` to optimize a `.ll` file, producing `.bc`.
fn run_opt(ll_path: &Path, bc_path: &Path, opt_level: u32) -> Result<(), PipelineError> {
    let _timer = crate::shared::pass_times::start("opt");
    let opt = find_tool("opt")?;
    let output = Command::new(&opt)
        .arg(ll_path)
        .arg("-o")
        .arg(bc_path)
        .arg(format!("-passes=default<O{opt_level}>"))
        .output()?;
    check_output("opt", &output)
}

/// Run `llc` to compile `.bc` → `.o`.
fn run_llc(bc_path: &Path, obj_path: &Path, opt_level: u32) -> Result<(), PipelineError> {
    let _timer = crate::shared::pass_times::start("llc");
    let llc = find_tool("llc")?;
    let mut cmd = Command::new(&llc);
    cmd.arg(bc_path)
        .arg("-o")
        .arg(obj_path)
        .arg("--filetype=obj")
        .arg(format!("-O{opt_level}"))
        .arg(format!("--mtriple={}", super::target::host_triple()));
    // macOS Mach-O is position-independent by default; Linux and Windows
    // require PIC for PIE executables (the default linker mode).
    if !cfg!(target_os = "macos") {
        cmd.arg("--relocation-model=pic");
    }
    let output = cmd.output()?;
    check_output("llc", &output)
}

/// Compile `.ll` → `.o` using a single `clang` invocation.
///
/// This replaces the `opt` + `llc` two-subprocess pipeline with a single
/// `clang -c -x ir` call, saving ~20-40ms of process spawn overhead.
/// Returns `None` if the detected C compiler is not clang-compatible.
fn run_clang_compile(
    ll_path: &Path,
    obj_path: &Path,
    opt_level: u32,
) -> Option<Result<(), PipelineError>> {
    let toolchain =
        crate::shared::pass_times::time("find toolchain", || detect_c_toolchain().ok())?;
    // Only clang supports `-x ir`. GCC and MSVC cl.exe do not.
    let cc = match &toolchain {
        CToolchain::Gcc { cc, .. } => {
            // Accept "clang", "clang-18", etc. Reject "gcc", "cc" (which may be gcc).
            // On macOS, `cc` is usually clang. On Linux, it may be gcc.
            if cc.contains("clang") || (cc == "cc" && cc_is_clang(cc)) {
                cc.clone()
            } else {
                return None;
            }
        }
        CToolchain::Msvc { .. } => return None,
    };
    let mut cmd = Command::new(&cc);
    cmd.arg("-c")
        .arg("-x")
        .arg("ir")
        .arg(ll_path)
        .arg("-o")
        .arg(obj_path)
        .arg(format!("-O{opt_level}"));
    let output = match crate::shared::pass_times::time("clang", || cmd.output()) {
        Ok(o) => o,
        Err(e) => return Some(Err(PipelineError::Io(e))),
    };
    Some(check_output("clang (ir→obj)", &output))
}

/// Compile one LLVM IR file to an object file.
///
/// Prefers a single `clang -c -x ir` invocation (one subprocess).
/// Falls back to `opt` + `llc` (two subprocesses) if clang rejects the IR.
pub fn compile_ir_to_object(
    ll_text: &str,
    obj_path: &Path,
    opt_level: u32,
) -> Result<(), PipelineError> {
    if let Some(parent) = obj_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let work_dir = unique_native_work_dir()?;
    let stem = obj_path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("module");
    let ll_path = work_dir.join(format!("{stem}.ll"));
    let bc_path = work_dir.join(format!("{stem}.bc"));

    emit_llvm_ir(ll_text, &ll_path)?;

    // Try single-process clang pipeline first (clang only).
    if let Some(result) = run_clang_compile(&ll_path, obj_path, opt_level) {
        cleanup_native_work_dir(&work_dir, &[&ll_path]);
        return result;
    }

    // Fallback: opt + llc (two subprocesses) for gcc/MSVC or when clang is unavailable.
    if opt_level > 0 {
        run_opt(&ll_path, &bc_path, opt_level)?;
        run_llc(&bc_path, obj_path, opt_level)?;
    } else {
        run_llc(&ll_path, obj_path, 0)?;
    }
    cleanup_native_work_dir(&work_dir, &[&ll_path, &bc_path]);
    Ok(())
}

/// Base directory for native build intermediates (`.ll`/`.bc`/`.o`).
///
/// Prefers `<cwd>/target/native/` **inside the project build tree** so generated
/// artifacts don't get scattered into the system temp dir — a fresh, unsigned
/// executable launched from `%TEMP%` is a heavily-weighted Windows Defender
/// dropper heuristic, and keeping every native intermediate under `target/` keeps
/// the build self-contained. Falls back to the system temp dir only when no
/// project `target/` parent exists (e.g. running outside a workspace).
fn native_build_base_dir() -> PathBuf {
    std::env::current_dir()
        .ok()
        .map(|d| d.join("target").join("native"))
        .filter(|d| d.parent().is_some_and(|p| p.exists()))
        .unwrap_or_else(|| std::env::temp_dir().join("flux_core_to_llvm"))
}

fn unique_native_work_dir() -> Result<PathBuf, PipelineError> {
    let build_id = NEXT_NATIVE_BUILD_ID.fetch_add(1, Ordering::Relaxed);
    let dir =
        native_build_base_dir().join(format!("flux_llvm_obj_{}_{}", std::process::id(), build_id));
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn cleanup_native_work_dir(work_dir: &Path, staged_files: &[&Path]) {
    for path in staged_files {
        let _ = fs::remove_file(path);
    }
    let _ = fs::remove_dir(work_dir);
}

/// Check if `lld` is available for the current toolchain.
fn has_lld() -> bool {
    // ld64.lld (Homebrew lld on macOS) is experimental: it rejects -stack_size
    // and misresolves Rust staticlib symbols. Use the system linker on macOS.
    if cfg!(target_os = "macos") {
        return false;
    }
    if cfg!(windows) {
        which("lld-link").is_some()
    } else {
        which("ld.lld").is_some() || which("ld.lld-18").is_some() || which("ld.lld-17").is_some()
    }
}

/// The file the linker writes for `exe_path`: on Windows, `.exe` is added
/// to a path without an extension.
pub fn linked_exe_path(exe_path: &Path) -> PathBuf {
    if cfg!(windows) && exe_path.extension().is_none() {
        exe_path.with_extension("exe")
    } else {
        exe_path.to_path_buf()
    }
}

/// The PDB a `-g` link writes beside the executable on Windows, where
/// Visual Studio and cdb look for it (0188 S11).
pub fn pdb_path(exe_path: &Path) -> PathBuf {
    linked_exe_path(exe_path).with_extension("pdb")
}

/// The debug information `write_debug_symbols` puts beside `binary` on macOS.
pub fn dsym_path(binary: &Path) -> PathBuf {
    let mut dsym = binary.as_os_str().to_owned();
    dsym.push(".dSYM");
    PathBuf::from(dsym)
}

/// Link-time optimization of the thin kind. Full LTO dropped runtime functions
/// that compiled objects call, and failed to link (KI-283).
const LTO_FLAG: &str = "-flto=thin";

/// Whether this machine can link with `--lto`. It needs a compiler that reads
/// LLVM IR and a linker that takes bitcode, and has been checked on macOS only.
pub fn lto_is_supported() -> bool {
    cfg!(target_os = "macos")
        && matches!(detect_c_toolchain(), Ok(CToolchain::Gcc { cc, .. }) if cc_is_clang(&cc))
}

/// The attributes that name the CPU clang compiles C for here, as LLVM IR has
/// them. Empty if clang gives none.
fn clang_cpu_attributes() -> Result<&'static str, PipelineError> {
    static ATTRIBUTES: OnceLock<String> = OnceLock::new();
    if let Some(attributes) = ATTRIBUTES.get() {
        return Ok(attributes);
    }
    let CToolchain::Gcc { cc, .. } = detect_c_toolchain()? else { return Ok("") };
    let work_dir = unique_native_work_dir()?;
    let c_path = work_dir.join("target.c");
    fs::write(&c_path, "void target(void) {}\n")?;
    let output =
        Command::new(cc).args(["-O2", "-S", "-emit-llvm", "-o", "-"]).arg(&c_path).output()?;
    cleanup_native_work_dir(&work_dir, &[&c_path]);
    check_output("clang (target attributes)", &output)?;
    let ir = String::from_utf8_lossy(&output.stdout);
    Ok(ATTRIBUTES.get_or_init(|| cpu_attributes_in(&ir)))
}

/// The `"target-cpu"` and `"target-features"` attributes in a module's IR.
fn cpu_attributes_in(ir: &str) -> String {
    let attribute = |name: &str| {
        let start = ir.find(&format!("\"{name}\"=\""))?;
        let value = start + name.len() + 4;
        Some(format!(" {}", &ir[start..=value + ir[value..].find('"')?]))
    };
    ["target-cpu", "target-features"].into_iter().filter_map(attribute).collect()
}

/// `ll_text` with `attributes` on every function it defines.
fn with_function_attributes(ll_text: &str, attributes: &str) -> String {
    let mut out = String::with_capacity(ll_text.len() * 2);
    for line in ll_text.split_inclusive('\n') {
        // The IR printer gives every definition `uwtable`.
        match line.starts_with("define ").then(|| line.rsplit_once(" uwtable")).flatten() {
            Some((head, tail)) => out.extend([head, " uwtable", attributes, tail]),
            None => out.push_str(line),
        }
    }
    out
}

/// Compiles one LLVM IR file to an object that holds bitcode, for a link with
/// `--lto`.
///
/// @KI-283: LLVM inlines a function only into one compiled for the same CPU.
/// Clang names one on every runtime function, and Flux's IR names none, so the
/// name is added here; without it no runtime function was inlined.
pub fn compile_ir_to_lto_object(
    ll_text: &str,
    obj_path: &Path,
    opt_level: u32,
) -> Result<(), PipelineError> {
    if let Some(parent) = obj_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let CToolchain::Gcc { cc, .. } = detect_c_toolchain()? else {
        return Err(PipelineError::ToolNotFound {
            tool: "clang",
            detail: "link-time optimization needs clang".into(),
        });
    };
    let work_dir = unique_native_work_dir()?;
    let ll_path = work_dir.join("module.ll");
    emit_llvm_ir(&with_function_attributes(ll_text, clang_cpu_attributes()?), &ll_path)?;
    let running = crate::shared::pass_times::start("clang");
    let output = Command::new(cc)
        .args(["-c", "-x", "ir", LTO_FLAG])
        .arg(format!("-O{opt_level}"))
        .arg(&ll_path)
        .arg("-o")
        .arg(obj_path)
        .output()?;
    drop(running);
    cleanup_native_work_dir(&work_dir, &[&ll_path]);
    check_output("clang (ir→bitcode)", &output)
}

/// Which build of the C runtime a program links.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RuntimeVariant {
    /// `libflux_rt.a`.
    #[default]
    Plain,
    /// `libflux_rt_debug.a`, built with `FLUX_DEBUG_HEAP`: freed blocks are
    /// kept and poisoned, and the next dup or drop of one stops the program
    /// with where it was allocated and freed (`flux --debug-heap`, 0188 S10c).
    DebugHeap,
    /// `libflux_rt_sanitize.a`, built with AddressSanitizer and
    /// UndefinedBehaviorSanitizer, for `cargo xtask sanitize` (0190 S15).
    /// Chosen by `FLUX_RT_SANITIZE=1`, so parity's runs inherit it. Not on
    /// MSVC.
    Sanitize,
    /// `libflux_rt_tsan.a`, built with ThreadSanitizer, for
    /// `cargo xtask sanitize --thread`: a count two threads update without
    /// atomics is a data race it reports. Chosen by `FLUX_RT_SANITIZE=thread`;
    /// it cannot share a build with AddressSanitizer. Not on MSVC.
    Tsan,
    /// `libflux_rt_lto.a`, compiled to LLVM bitcode, so that linking with
    /// `--lto` can inline it into Flux code (KI-283).
    Lto,
}

impl RuntimeVariant {
    /// The library's name without `lib` or an extension: what `-l` takes.
    pub fn stem(self) -> &'static str {
        match self {
            RuntimeVariant::Plain => "flux_rt",
            RuntimeVariant::DebugHeap => "flux_rt_debug",
            RuntimeVariant::Sanitize => "flux_rt_sanitize",
            RuntimeVariant::Tsan => "flux_rt_tsan",
            RuntimeVariant::Lto => "flux_rt_lto",
        }
    }

    /// The library's file name in `runtime/c`.
    pub fn file_name(self) -> String {
        if cfg!(windows) { format!("{}.lib", self.stem()) } else { format!("lib{}.a", self.stem()) }
    }

    /// The compile flags this build adds: definitions, or sanitizers.
    fn defines(self, msvc: bool) -> &'static [&'static str] {
        match (self, msvc) {
            (RuntimeVariant::Plain, _)
            | (RuntimeVariant::Sanitize | RuntimeVariant::Tsan | RuntimeVariant::Lto, true) => &[],
            (RuntimeVariant::DebugHeap, false) => &["-DFLUX_DEBUG_HEAP"],
            (RuntimeVariant::DebugHeap, true) => &["/DFLUX_DEBUG_HEAP"],
            // A report stops the program, so a parity run sees it fail.
            (RuntimeVariant::Sanitize, false) => &[
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=undefined",
                "-fno-omit-frame-pointer",
            ],
            (RuntimeVariant::Tsan, false) => {
                &["-fsanitize=thread", "-fno-omit-frame-pointer", "-DFLUX_TSAN_COUNTS"]
            }
            // @KI-283: the linker gives every object the newest DWARF version
            // among its inputs. Flux emits version 4, and a trace loses the
            // names of its frames when the runtime raises that to 5.
            (RuntimeVariant::Lto, false) => &[LTO_FLAG, "-gdwarf-4"],
        }
    }

    /// What linking a program against this build adds: the sanitizers'
    /// own runtimes.
    fn link_flags(self) -> &'static [&'static str] {
        match self {
            RuntimeVariant::Sanitize => &["-fsanitize=address,undefined"],
            RuntimeVariant::Tsan => &["-fsanitize=thread"],
            RuntimeVariant::Lto => &[LTO_FLAG, "-O2"],
            RuntimeVariant::Plain | RuntimeVariant::DebugHeap => &[],
        }
    }

    /// The variant `FLUX_RT_SANITIZE` asks for, when the debug heap is not:
    /// `thread` for ThreadSanitizer, any other value but `0` for
    /// AddressSanitizer and UndefinedBehaviorSanitizer.
    pub fn from_env(debug_heap: bool) -> Self {
        if debug_heap {
            return RuntimeVariant::DebugHeap;
        }
        match std::env::var_os("FLUX_RT_SANITIZE") {
            Some(v) if v == "thread" => RuntimeVariant::Tsan,
            Some(v) if !v.is_empty() && v != "0" => RuntimeVariant::Sanitize,
            _ => RuntimeVariant::Plain,
        }
    }

    /// The variant for a build that asks for link-time optimization with `lto`.
    /// The debug heap and the sanitizers are for finding faults, and keep
    /// their own runtime.
    pub fn for_build(debug_heap: bool, lto: bool) -> Self {
        match Self::from_env(debug_heap) {
            RuntimeVariant::Plain if lto => RuntimeVariant::Lto,
            variant => variant,
        }
    }

    /// What this build adds to an object file's name, so two builds never
    /// share one.
    fn object_suffix(self) -> &'static str {
        match self {
            RuntimeVariant::Plain => "",
            RuntimeVariant::DebugHeap => ".debug",
            RuntimeVariant::Sanitize => ".sanitize",
            RuntimeVariant::Tsan => ".tsan",
            RuntimeVariant::Lto => ".lto",
        }
    }
}

/// What the Windows linker is told about debug information. `lld-link`
/// keeps the Flux DWARF line table in every .exe (`/DEBUG:DWARF`): the
/// program's own traces read it (0188 S10a), since dbghelp reads only a
/// PDB. With `debug`, it also writes the program's CodeView into a PDB
/// for Visual Studio and cdb (S11). MSVC's `link.exe` keeps no DWARF, so
/// a program it links names no Flux frames.
fn windows_debug_args(exe_path: &Path, debug: bool, lld: bool) -> Vec<String> {
    let mut args = Vec::new();
    if debug {
        args.push("/DEBUG".to_string());
    }
    if lld {
        // Without `NOSYMTAB`, `DWARF` also keeps a COFF symbol table that
        // nothing reads, doubling the size of the .exe.
        args.extend(["/DEBUG:DWARF".to_string(), "/DEBUG:NOSYMTAB".to_string()]);
    }
    if !args.is_empty() {
        // `/DEBUG` turns off dropping unused code, which keeps the whole
        // Rust staticlib: ten times the size. Turn it back on.
        args.extend(["/OPT:REF".to_string(), "/OPT:ICF".to_string()]);
    }
    if debug {
        args.push(format!("/PDB:{}", pdb_path(exe_path).display()));
    }
    args
}

/// Link `.o`/`.obj` + runtime library → executable. With `debug`, the
/// Windows linker also writes the program's CodeView into a PDB.
///
/// Prefers `lld` (LLVM's linker) when available for faster linking.
/// Falls back to system linker (`cc`/`link.exe`) if `lld` is not found.
fn run_linker(
    obj_paths: &[PathBuf],
    exe_path: &Path,
    runtime_lib_dir: Option<&Path>,
    runtime: RuntimeVariant,
    debug: bool,
    lto_objects: Option<&Path>,
) -> Result<(), PipelineError> {
    if let Some(parent) = exe_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let toolchain = detect_c_toolchain()?;
    let use_lld = has_lld();

    match &toolchain {
        CToolchain::Msvc { .. } => {
            // Prefer lld-link over MSVC link.exe when available.
            let linker = if use_lld { "lld-link" } else { "link" };
            let mut cmd = Command::new(linker);
            cmd.args(["/nologo", "/subsystem:console"])
                .arg(format!("/OUT:{}", linked_exe_path(exe_path).display()))
                .args(obj_paths);
            cmd.args(windows_debug_args(exe_path, debug, use_lld));
            // Set large stack size for deeply recursive programs.
            cmd.arg("/STACK:67108864"); // 64 MB stack
            // Rust staticlib (defines flux_async_*) must precede flux_rt.lib
            // (which references those symbols) — MSVC linker is also order-sensitive.
            if let Some(path) = rust_staticlib_path() {
                cmd.arg(path);
            }
            if let Some(dir) = runtime_lib_dir {
                cmd.arg(format!("/LIBPATH:{}", dir.display()));
                cmd.arg(runtime.file_name());
            }
            // Link the C runtime and kernel libraries. Rust's std (in the
            // staticlib) takes WaitOnAddress and WakeByAddress* from
            // synchronization.lib.
            cmd.args(["libcmt.lib", "kernel32.lib", "synchronization.lib"]);
            let output = cmd.output()?;
            check_output(if use_lld { "lld-link" } else { "link" }, &output)
        }
        CToolchain::Gcc { cc, .. } => {
            let mut cmd = Command::new(cc);
            cmd.args(obj_paths).arg("-o").arg(linked_exe_path(exe_path));
            // Use lld for faster linking when available.
            if use_lld {
                cmd.arg("-fuse-ld=lld");
            }
            if let Some(dir) = runtime_lib_dir {
                cmd.arg(format!("-L{}", dir.display()));
                cmd.arg(format!("-l{}", runtime.stem()));
            }
            cmd.args(runtime.link_flags());
            // @KI-283: on macOS a program's lines stay in the objects it was
            // linked from. These the linker makes itself, and it deletes them
            // unless it is told where to keep them.
            if let Some(dir) = lto_objects {
                fs::create_dir_all(dir)?;
                cmd.arg(format!("-Wl,-object_path_lto,{}", dir.display()));
            }
            // libflux.a defines the Rust async bridge symbols referenced by
            // libflux_rt.a. Unix archive linkers extract members left-to-right,
            // so the provider archive must follow the C runtime archive.
            if let Some(path) = rust_staticlib_path() {
                cmd.arg(path);
            }
            if cfg!(windows) {
                // Windows: set subsystem and stack size via lld-link.
                cmd.args(["-Wl,/subsystem:console", "-Wl,/STACK:67108864"]);
                // The Rust staticlib linked for native async pulls in small
                // portions of `std` that reference these Windows system libs.
                cmd.args(["-luserenv", "-lntdll", "-lsynchronization"]);
                cmd.args(
                    windows_debug_args(exe_path, debug, use_lld)
                        .into_iter()
                        .map(|arg| format!("-Wl,{arg}")),
                );
            }
            // Set large stack size for deeply recursive programs.
            #[cfg(target_os = "macos")]
            cmd.args(["-Wl,-stack_size,0x4000000"]); // 64 MB stack
            // Drop the unused parts of the Rust staticlib, as `/OPT:REF` does
            // on Windows: without this a program carries all of it, ten times
            // the size, and `dsymutil` copies all its DWARF into the dSYM.
            // Nothing in the program calls the `flux_debug_*` functions or
            // reads the `flux_debug_types_*` globals: `flux_lldb.py` does.
            // Exporting them keeps them.
            #[cfg(target_os = "macos")]
            cmd.args(["-Wl,-dead_strip", "-Wl,-exported_symbol,_flux_debug_*"]);
            // Link math library on Linux.
            #[cfg(target_os = "linux")]
            cmd.arg("-lm");
            // Link pthreads on Linux (Task.spawn worker threads).
            #[cfg(target_os = "linux")]
            cmd.arg("-lpthread");
            let output = cmd.output()?;
            check_output("cc", &output)
        }
    }
}

fn rust_staticlib_path() -> Option<PathBuf> {
    RUST_STATICLIB.get_or_init(discover_rust_staticlib).clone()
}

/// The Cargo profile directory for `exe`, and the staticlib archives under it
/// that could be the one to link, newest first.
fn staticlib_candidates(exe: &Path) -> Option<(PathBuf, Vec<PathBuf>)> {
    let exe_dir = exe.parent()?;
    let name_of = |dir: &Path| dir.file_name().and_then(|n| n.to_str()).map(str::to_owned);

    // The main `flux` binary lands in target/<profile>/. Test binaries land in
    // target/<profile>/deps/, or since Cargo 1.100 in
    // target/<profile>/build/<package>/<hash>/out/.
    // @KI-196: recognise the build-dir layout as well as deps/.
    let build_dir = exe_dir.parent().and_then(Path::parent).and_then(Path::parent);
    let profile_dir = if name_of(exe_dir).as_deref() == Some("deps") {
        exe_dir.parent()?.to_path_buf()
    } else if name_of(exe_dir).as_deref() == Some("out")
        && build_dir.and_then(name_of).as_deref() == Some("build")
    {
        build_dir?.parent()?.to_path_buf()
    } else {
        exe_dir.to_path_buf()
    };

    let is_hashed_archive = |p: &Path| {
        let name = p.file_name().and_then(|f| f.to_str()).unwrap_or("");
        (name.starts_with("libflux-") && name.ends_with(".a"))
            || (name.starts_with("flux-") && name.ends_with(".lib"))
    };
    let archives_in = |dir: &Path| -> Vec<PathBuf> {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| is_hashed_archive(p))
            .collect()
    };

    // @KI-196: the build-dir layout has no deps/. Its archives sit in each
    // build/flux/<hash>/out/, and Cargo also copies the newest to the profile.
    let mut candidates = archives_in(&profile_dir.join("deps"));
    for out in fs::read_dir(profile_dir.join("build").join("flux")).into_iter().flatten().flatten()
    {
        candidates.extend(archives_in(&out.path().join("out")));
    }
    let uplifted = profile_dir.join(if cfg!(windows) { "flux.lib" } else { "libflux.a" });
    if uplifted.is_file() {
        candidates.push(uplifted);
    }
    candidates.sort_by_key(|p| {
        fs::metadata(p).and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::UNIX_EPOCH)
    });
    candidates.reverse(); // newest first
    Some((profile_dir, candidates))
}

fn discover_rust_staticlib() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;

    // The archive must export the sentinels proving it was built with
    // --features llvm (a feature-less build lacks flux_async_* symbols) and
    // is recent enough for the runtime it links with: the C runtime calls
    // the effect tape's `flux_tape_*` (proposal 0188 S1) and the debugger's
    // `flux_async_debug_block` (S8b) and the tape's thread ordering,
    // `flux_tape_ordered_begin` (S8c), and `flux_tape_init` with the program
    // hash, which came with `flux_debug_tape_events` (S9b), the panic trace's
    // `flux_print_backtrace` (S10a) and the debug heap's `flux_capture_site`
    // (S10c); an archive left from an older build lacks them.
    let has_sentinel = |path: &Path| {
        archive_exports_symbols(
            path,
            &[
                "flux_async_run_root",
                "flux_tape_init",
                "flux_async_debug_block",
                "flux_tape_ordered_begin",
                "flux_debug_tape_events",
                "flux_print_backtrace",
                "flux_capture_site",
            ],
        )
    };
    choose_staticlib(&exe, has_sentinel)
}

/// The archive `exe` links: the newest of its candidates that `has_sentinel`
/// accepts, remembered in a sidecar file because that check is slow.
fn choose_staticlib(exe: &Path, has_sentinel: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let (profile_dir, candidates) = staticlib_candidates(exe)?;

    // Fast path: the choice made after this same build, so `nm` need not read
    // hundreds of MB again on every native build.
    //
    // @KI-309: Cargo keeps the archives of earlier builds, so the remembered
    // one can't tell that a newer one exists. The sidecar also names the
    // newest archive there was, which need not be the one chosen: it may have
    // been built without the native backend.
    let newest = archive_record(candidates.first()?)?;
    let sidecar = profile_dir.join("flux-staticlib.path");
    if let Ok(remembered) = fs::read_to_string(&sidecar)
        && let Some(path) = remembered.lines().next().map(PathBuf::from)
        && let Some(chosen) = archive_record(&path)
        && remembered == format!("{chosen}{newest}")
    {
        return Some(path);
    }

    // Slow path: check each candidate, newest first.
    let found = candidates.into_iter().find(|p| has_sentinel(p))?;
    if let Some(chosen) = archive_record(&found) {
        let _ = fs::write(&sidecar, format!("{chosen}{newest}"));
    }
    Some(found)
}

/// Two lines that identify the archive at `path` as it is now, for the
/// staticlib sidecar: its path, then its size and modification time.
fn archive_record(path: &Path) -> Option<String> {
    let metadata = fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(format!("{}\n{} {}\n", path.to_string_lossy(), metadata.len(), modified.as_nanos()))
}

/// Whether the archive at `path` exports every one of `symbols`, read from
/// a single listing: each `nm` run reads the whole archive.
fn archive_exports_symbols(path: &Path, symbols: &[&str]) -> bool {
    // Prefer llvm-nm: Xcode's nm emits "Unknown attribute kind" errors on
    // Rust-produced LLVM bitcode (LLVM version mismatch) and may return false
    // negatives. Both tools exit non-zero when any object file errors, even if
    // the target symbol was found in other objects — so we check stdout
    // regardless of exit code, as long as the process ran at all.
    for tool in ["llvm-nm", "nm"] {
        let Ok(output) = Command::new(tool).arg("-g").arg(path).output() else {
            continue;
        };
        let stdout = String::from_utf8_lossy(&output.stdout);
        if symbols.iter().all(|symbol| stdout.contains(symbol)) {
            return true;
        }
    }
    false
}

/// Writes the debug information of a linked binary next to it, where a
/// debugger finds it after the objects it came from are gone. On macOS the
/// linker leaves DWARF in the object files and `dsymutil` collects it into
/// `<binary>.dSYM`; elsewhere it is in the binary already.
pub fn write_debug_symbols(binary: &Path) {
    if !cfg!(target_os = "macos") {
        return;
    }
    // Each `dsymutil` holds the runtime's DWARF too, hundreds of MB: many
    // builds at once (a test suite's) exhausted a 24 GB machine. Take one
    // of a few machine-wide slots first.
    let slot = DsymutilSlot::acquire();
    let status = Command::new("dsymutil").arg(binary).stdout(std::process::Stdio::null()).status();
    drop(slot);
    match status {
        Ok(status) if status.success() => write_dsym_script(binary),
        Ok(status) => eprintln!(
            "warning: dsymutil failed ({status}); debug information for {} stays in its object files",
            binary.display()
        ),
        Err(err) => eprintln!(
            "warning: cannot run dsymutil ({err}); debug information for {} stays in its object files",
            binary.display()
        ),
    }
}

/// One of the machine's `dsymutil` slots, held while it runs: a lock on
/// `<temp>/flux-dsymutil/slot-<n>.lock`, released when dropped or when the
/// process ends. `FLUX_DSYMUTIL_JOBS` sets how many (2 by default).
struct DsymutilSlot(Option<fs::File>);

impl DsymutilSlot {
    fn acquire() -> Self {
        let slots = std::env::var("FLUX_DSYMUTIL_JOBS")
            .ok()
            .and_then(|jobs| jobs.parse::<usize>().ok())
            .filter(|jobs| *jobs > 0)
            .unwrap_or(2);
        let dir = std::env::temp_dir().join("flux-dsymutil");
        if fs::create_dir_all(&dir).is_err() {
            return Self(None);
        }
        let files: Vec<fs::File> = (0..slots)
            .filter_map(|slot| {
                fs::OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .write(true)
                    .open(dir.join(format!("slot-{slot}.lock")))
                    .ok()
            })
            .collect();
        if files.is_empty() {
            return Self(None);
        }
        loop {
            for file in &files {
                if file.try_lock().is_ok() {
                    return Self(file.try_clone().ok());
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

impl Drop for DsymutilSlot {
    fn drop(&mut self) {
        if let Some(file) = &self.0 {
            let _ = file.unlock();
        }
    }
}

/// Puts `flux_lldb.py` in the binary's dSYM, where lldb and Xcode look for
/// a script that formats its values: `Contents/Resources/Python/<name>.py`,
/// named after the binary with characters Python cannot import replaced.
fn write_dsym_script(binary: &Path) {
    let Some(name) = binary.file_name().map(|name| name.to_string_lossy()) else {
        return;
    };
    let module: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let dir = dsym_path(binary).join("Contents/Resources/Python");
    let written = fs::create_dir_all(&dir)
        .and_then(|()| fs::write(dir.join(format!("{module}.py")), crate::debuginfo::LLDB_SCRIPT));
    if let Err(err) = written {
        eprintln!("warning: cannot add flux_lldb.py to the dSYM: {err}");
    }
}

pub fn link_objects(
    object_paths: &[PathBuf],
    output_path: &Path,
    runtime_lib_dir: Option<&Path>,
    runtime: RuntimeVariant,
    debug: bool,
    lto_objects: Option<&Path>,
) -> Result<(), PipelineError> {
    run_linker(object_paths, output_path, runtime_lib_dir, runtime, debug, lto_objects)
}

/// What a link of `object_paths` reads: each file with its size and time, and
/// the choices that change the command. Two equal stamps link the same program.
pub fn link_stamp(
    object_paths: &[PathBuf],
    runtime_lib_dir: Option<&Path>,
    runtime: RuntimeVariant,
    debug: bool,
) -> String {
    let mut stamp = format!(
        "{}\n{} debug={debug}\n",
        crate::shared::cache_paths::compiler_build_id(),
        runtime.stem(),
    );
    let runtime_lib = runtime_lib_dir.map(|dir| dir.join(runtime.file_name()));
    let staticlib = rust_staticlib_path();
    for path in object_paths.iter().chain(&runtime_lib).chain(&staticlib) {
        let metadata = fs::metadata(path).ok();
        let modified = metadata
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |age| age.as_nanos());
        let len = metadata.map_or(0, |m| m.len());
        stamp.push_str(&format!("{} {len} {modified}\n", path.display()));
    }
    stamp
}

/// Bundle multiple `.o` files into a static archive (`.a` / `.lib`).
///
/// If `archive_path` already exists and is newer than all `obj_paths`,
/// the existing archive is reused. Returns the archive path.
pub fn create_archive(obj_paths: &[PathBuf], archive_path: &Path) -> Result<(), PipelineError> {
    if let Some(parent) = archive_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let toolchain = detect_c_toolchain()?;
    match &toolchain {
        CToolchain::Gcc { ar, .. } => {
            // Remove stale archive so `ar rcs` doesn't accumulate old members.
            let _ = fs::remove_file(archive_path);
            let mut cmd = Command::new(ar);
            cmd.args(["rcs"]).arg(archive_path);
            for obj in obj_paths {
                cmd.arg(obj);
            }
            let output = cmd.output()?;
            check_output("ar", &output)
        }
        CToolchain::Msvc { lib_tool, .. } => {
            let mut cmd = Command::new(lib_tool);
            cmd.args(["/nologo"]).arg(format!("/OUT:{}", archive_path.display()));
            for obj in obj_paths {
                cmd.arg(obj);
            }
            let output = cmd.output()?;
            check_output("lib", &output)
        }
    }
}

/// Check if `archive_path` exists and is newer than all `obj_paths`.
pub fn archive_is_up_to_date(obj_paths: &[PathBuf], archive_path: &Path) -> bool {
    let archive_mtime = match fs::metadata(archive_path).and_then(|m| m.modified()) {
        Ok(t) => t,
        Err(_) => return false,
    };
    // Verify every object is present in the archive by name — a new stdlib module
    // (e.g. Flow.Channel added after the archive was built) would pass the mtime
    // check if its .o happens to share a timestamp with the archive, but would
    // silently be missing from the archive, causing undefined symbol errors.
    let Some(archive_members) = archive_members(archive_path) else {
        return false;
    };
    obj_paths.iter().all(|obj| {
        let name = obj.file_name().and_then(|f| f.to_str()).unwrap_or("").to_owned();
        if !archive_members.contains(&name) {
            return false;
        }
        fs::metadata(obj).and_then(|m| m.modified()).is_ok_and(|t| t <= archive_mtime)
    })
}

/// The file names of the members of `archive_path`, listed by the archiver
/// `create_archive` built it with. A bare `ar` does not exist beside
/// `llvm-ar` on Windows, so asking it made every archive look stale.
fn archive_members(archive_path: &Path) -> Option<std::collections::HashSet<String>> {
    let output = match detect_c_toolchain().ok()? {
        CToolchain::Gcc { ar, .. } => Command::new(ar).arg("t").arg(archive_path).output(),
        CToolchain::Msvc { lib_tool, .. } => {
            Command::new(lib_tool).args(["/nologo", "/list"]).arg(archive_path).output()
        }
    }
    .ok()?;
    if !output.status.success() {
        return None;
    }
    // `lib /list` prints each member's path as it was added; `ar t` prints
    // its name. Either way the name is what an object is matched by.
    let members = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            Path::new(line).file_name().map_or(line, |n| n.to_str().unwrap_or(line)).to_owned()
        })
        .collect();
    Some(members)
}

/// Compile LLVM IR to a native binary.
///
/// Steps: `.ll` → `opt` → `.bc` → `llc` → `.o` → `cc` → executable.
pub fn compile_to_binary(config: &PipelineConfig) -> Result<PipelineResult, PipelineError> {
    // Use target/native/ inside the project (if available) to avoid Windows
    // Application Control policies that block unsigned executables from temp dirs.
    let base_dir = native_build_base_dir();
    std::fs::create_dir_all(&base_dir)?;
    let build_id = NEXT_NATIVE_BUILD_ID.fetch_add(1, Ordering::Relaxed);
    let dir = base_dir.join(format!("flux_{}_{}", std::process::id(), build_id));
    std::fs::create_dir_all(&dir)?;

    let ll_path = dir.join("program.ll");
    let bc_path = dir.join("program.bc");
    let obj_path = dir.join(if cfg!(windows) { "program.obj" } else { "program.o" });

    emit_llvm_ir(&config.ll_text, &ll_path)?;

    if config.opt_level > 0 {
        run_opt(&ll_path, &bc_path, config.opt_level)?;
        run_llc(&bc_path, &obj_path, config.opt_level)?;
    } else {
        // Skip opt for -O0: compile .ll directly with llc.
        run_llc(&ll_path, &obj_path, 0)?;
    }

    let exe_path = config.output_path.clone().unwrap_or_else(|| dir.join("program"));

    run_linker(
        std::slice::from_ref(&obj_path),
        &exe_path,
        config.runtime_lib_dir.as_deref(),
        RuntimeVariant::Plain,
        false,
        None,
    )?;

    // Clean up intermediates (keep the output binary).
    let _ = std::fs::remove_file(&ll_path);
    let _ = std::fs::remove_file(&bc_path);
    let _ = std::fs::remove_file(&obj_path);

    Ok(PipelineResult::EmittedBinary { path: exe_path })
}

/// Compile LLVM IR and execute the resulting binary immediately.
pub fn compile_and_run(config: &PipelineConfig) -> Result<PipelineResult, PipelineError> {
    let result = compile_to_binary(config)?;
    let PipelineResult::EmittedBinary { ref path } = result else { unreachable!() };

    let output = Command::new(path).status()?;
    let exit_code = output.code().unwrap_or(1);

    // Clean up the temporary binary.
    let _ = std::fs::remove_file(path);
    // Clean up the temp directory.
    if let Some(parent) = path.parent() {
        let _ = std::fs::remove_dir(parent);
    }

    Ok(PipelineResult::Executed { exit_code })
}

/// Return a human-readable description of the detected toolchain and target
/// for `--verbose` output, e.g. `"Apple clang 16.0.0, target: arm64-apple-darwin, pipeline: clang -x ir (single-pass)"`.
///
/// The result is cached in a `OnceLock` so the `cc --version` subprocess
/// is only spawned once per process.
pub fn toolchain_info() -> &'static str {
    TOOLCHAIN_INFO_CACHE.get_or_init(|| {
        let toolchain = match detect_c_toolchain() {
            Ok(tc) => tc,
            Err(_) => return "unknown (no C compiler found)".into(),
        };
        let (version_line, is_clang) = match &toolchain {
            CToolchain::Gcc { cc, .. } => {
                let first_line = cc_version(cc)
                    .and_then(|v| v.lines().next().map(|l| l.trim().to_string()))
                    .unwrap_or_else(|| cc.clone());
                (first_line, cc_is_clang(cc))
            }
            CToolchain::Msvc { cc, .. } => (format!("msvc ({cc})"), false),
        };
        let target = super::target::host_triple();
        let pipeline = if is_clang { "clang -x ir (single-pass)" } else { "opt + llc (two-pass)" };
        format!("{version_line}, target: {target}, pipeline: {pipeline}")
    })
}

/// Detected C toolchain on the current system.
enum CToolchain {
    /// GCC/Clang-compatible: `cc`/`clang` + `ar`/`llvm-ar` (Unix flags).
    Gcc { cc: String, ar: String },
    /// MSVC: `cl.exe` + `lib.exe` (MSVC flags, Developer Command Prompt).
    Msvc { cc: String, lib_tool: String },
}

/// Whether `cc` is clang: by its name, or, for a plain `cc` as on macOS, by
/// what `--version` says.
fn cc_is_clang(cc: &str) -> bool {
    cc.contains("clang") || cc_version(cc).is_some_and(|v| v.contains("clang"))
}

/// What `cc --version` prints, or `None` if it could not be run. Asked once
/// per compiler per process: every module compiled and every build's runtime
/// check asked again, about 0.1 s of each native compile. Keyed by name
/// because `detect_c_toolchain` rereads `CC` each time.
fn cc_version(cc: &str) -> Option<String> {
    let cache = CC_VERSION.get_or_init(|| Mutex::new(HashMap::new()));
    let mut cache = cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    cache
        .entry(cc.to_string())
        .or_insert_with(|| {
            Command::new(cc)
                .arg("--version")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        })
        .clone()
}

/// Detect the available C toolchain.
///
/// Priority:
/// 1. `CC`/`AR` environment variables (user override).
/// 2. On Windows: `clang` + `llvm-ar` (works from any terminal).
/// 3. On Windows: `cl.exe` + `lib.exe` (requires Developer Command Prompt).
/// 4. On Unix: `cc` + `ar` (always available).
fn detect_c_toolchain() -> Result<CToolchain, PipelineError> {
    // 1. User override via environment variables.
    if let Ok(cc) = std::env::var("CC") {
        let is_msvc = cc == "cl" || cc == "cl.exe";
        if is_msvc {
            let lib_tool = std::env::var("AR").unwrap_or_else(|_| "lib".into());
            return Ok(CToolchain::Msvc { cc, lib_tool });
        }
        let ar = std::env::var("AR").unwrap_or_else(|_| "ar".into());
        return Ok(CToolchain::Gcc { cc, ar });
    }

    if cfg!(windows) {
        // 2. Try clang + llvm-ar (winget LLVM, any terminal).
        if which("clang").is_some() {
            let ar = if which("llvm-ar").is_some() { "llvm-ar".into() } else { "ar".into() };
            return Ok(CToolchain::Gcc { cc: "clang".into(), ar });
        }
        // 3. Try MSVC cl.exe (Developer Command Prompt).
        if which("cl").is_some() {
            return Ok(CToolchain::Msvc { cc: "cl".into(), lib_tool: "lib".into() });
        }
        return Err(PipelineError::ToolNotFound {
            tool: "cc",
            detail: "No C compiler found. Either install LLVM (`winget install LLVM.LLVM`) \
                     or run from a Visual Studio Developer Command Prompt."
                .into(),
        });
    }

    // 4. Unix: cc + ar.
    Ok(CToolchain::Gcc { cc: "cc".into(), ar: "ar".into() })
}

/// Build the Flux C runtime as a static library if it doesn't exist.
///
/// This mirrors what `make` does in `runtime/c/`, but runs automatically
/// so users never need to build the C runtime manually.
///
/// On Unix: produces `libflux_rt.a` using `cc` + `ar`.
/// On Windows: produces `flux_rt.lib` using `clang` + `llvm-ar` or `cl.exe` + `lib.exe`.
/// The debug-heap variant is `libflux_rt_debug.a` / `flux_rt_debug.lib`.
pub fn ensure_runtime_lib(
    runtime_c_dir: &Path,
    variant: RuntimeVariant,
) -> Result<(), PipelineError> {
    let toolchain = detect_c_toolchain()?;

    let lib_name = variant.file_name();
    let lib_path = runtime_c_dir.join(&lib_name);

    // The runtime source tree is shared by every native Flux process. A
    // parallel test run can therefore enter this function once per child
    // process, and compiling directly to runtime/c/*.o plus ar-ing directly
    // to libflux_rt.a lets those processes observe half-written artifacts.
    // Serialize the check/build/recheck sequence across processes. The lock
    // is deliberately a small create_new file so this works without an extra
    // platform-specific dependency.
    let _lock = RuntimeBuildLock::acquire(runtime_c_dir)?;

    // The compile flags, kept beside the library so a change to them
    // rebuilds it, as a changed source does.
    let flags = runtime_compile_flags(&toolchain, variant);
    let flags_stamp = flags.join(" ");
    let flags_path = runtime_c_dir.join(format!("{lib_name}.flags"));
    let same_flags = std::fs::read_to_string(&flags_path).is_ok_and(|kept| kept == flags_stamp);

    if lib_path.exists() && same_flags {
        // Check if any .c or .h file is newer than the library
        let lib_mtime = std::fs::metadata(&lib_path).and_then(|m| m.modified()).ok();
        let sources_newer = lib_mtime.is_none_or(|lib_t| {
            let mut newer = false;
            for ext in &["c", "h"] {
                if let Ok(entries) = std::fs::read_dir(runtime_c_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.extension().and_then(|e| e.to_str()) == Some(ext)
                            && let Ok(src_t) = std::fs::metadata(&p).and_then(|m| m.modified())
                            && src_t > lib_t
                        {
                            newer = true;
                        }
                    }
                }
            }
            newer
        });
        if !sources_newer {
            return Ok(());
        }
    }

    let obj_ext = match &toolchain {
        CToolchain::Msvc { .. } => ".obj",
        CToolchain::Gcc { .. } if cfg!(windows) => ".obj",
        CToolchain::Gcc { .. } => ".o",
    };
    // @KI-283: every variant is built from the one file, so the debug heap and
    // the sanitizers check the runtime as programs link it.
    let obj = runtime_c_dir.join(format!("runtime{}{obj_ext}", variant.object_suffix()));
    compile_c_object(
        &toolchain,
        &flags,
        &runtime_c_dir.join("runtime.c"),
        &obj,
        runtime_c_dir,
        "runtime",
    )?;
    let archived = create_archive(std::slice::from_ref(&obj), &lib_path);
    let _ = std::fs::remove_file(&obj);
    archived?;
    std::fs::write(&flags_path, flags_stamp)?;

    Ok(())
}

/// Builds a C program against the C runtime and links it as a Flux program
/// is linked: the runtime's `main` calls the `flux_main` that `sources`
/// define. The runtime's own C tests are built this way, so they compile
/// with the runtime's flags and see the same link as native programs.
pub fn build_c_program(
    sources: &[PathBuf],
    runtime_c_dir: &Path,
    variant: RuntimeVariant,
    exe_path: &Path,
) -> Result<(), PipelineError> {
    ensure_runtime_lib(runtime_c_dir, variant)?;
    let toolchain = detect_c_toolchain()?;
    let flags = runtime_compile_flags(&toolchain, variant);
    let work_dir = unique_native_work_dir()?;
    let mut objects = Vec::new();
    for src in sources {
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("program");
        let obj = work_dir.join(format!("{stem}.obj"));
        compile_c_object(&toolchain, &flags, src, &obj, runtime_c_dir, "C program")?;
        objects.push(obj);
    }
    let linked = run_linker(&objects, exe_path, Some(runtime_c_dir), variant, false, None);
    let staged: Vec<&Path> = objects.iter().map(PathBuf::as_path).collect();
    cleanup_native_work_dir(&work_dir, &staged);
    linked
}

/// The flags every C file of the runtime, and every C program built against
/// it, is compiled with.
fn runtime_compile_flags(toolchain: &CToolchain, variant: RuntimeVariant) -> Vec<&'static str> {
    // Debuggers read the runtime's debug information too: DWARF, or CodeView
    // on Windows, where clang's `-g` already gives it and `cl` needs `/Z7`
    // (0188 S11).
    let mut flags: Vec<&'static str> = match toolchain {
        CToolchain::Msvc { .. } => vec!["/nologo", "/c", "/O2", "/W3", "/Z7"],
        CToolchain::Gcc { .. } => vec!["-std=c11", "-Wall", "-O2", "-g", "-c"],
    };
    // @KI-283: a block is written as one struct and read as another: a closure
    // in effects.c and flux_rt.c, a freed block on rc.c's free lists. Compiled
    // as one file, the compiler sees both sides, and could reorder them.
    if matches!(toolchain, CToolchain::Gcc { .. }) {
        flags.push("-fno-strict-aliasing");
    }
    // A caught panic unwinds through the runtime's own frames between a try
    // and the Flux code it calls (KI-126), which needs their unwind tables.
    // `-fexceptions` makes that unwind release what an effect prompt holds
    // (KI-133).
    if matches!(toolchain, CToolchain::Gcc { .. }) && !cfg!(windows) {
        flags.push("-funwind-tables");
        flags.push("-fexceptions");
    }
    // GCC moves a function's cold blocks to a `.cold` part away from it.
    // lldb-18 takes the function to span everything from its start to that
    // part's end, so a runtime function laid out between them, such as the
    // compose trampoline, unwinds with the split function's rules and the
    // backtrace stops there (KI-136). Clang does not split by default and
    // rejects the flag.
    if let CToolchain::Gcc { cc, .. } = &toolchain
        && !cc_is_clang(cc)
    {
        flags.push("-fno-reorder-blocks-and-partition");
    }
    // On Windows, the C runtime uses MS SEH (`__try` / `__except` /
    // `RaiseException`) to unwind across LLVM-emitted Flux frames
    // — Windows `longjmp` walks the SEH chain and trips on
    // STATUS_BAD_FUNCTION_TABLE when LLVM `.pdata` is incomplete.
    // Strict `-std=c11` disables MS extensions; re-enable them so
    // clang actually generates SEH unwind info for `__try`.
    if matches!(toolchain, CToolchain::Gcc { .. }) && cfg!(windows) {
        flags.extend(["-fms-extensions", "-fms-compatibility"]);
    }
    flags.extend(variant.defines(matches!(toolchain, CToolchain::Msvc { .. })));
    flags
}

/// Compiles one C file to an object, with the runtime's headers in reach.
fn compile_c_object(
    toolchain: &CToolchain,
    flags: &[&str],
    src: &Path,
    obj: &Path,
    include_dir: &Path,
    what: &'static str,
) -> Result<(), PipelineError> {
    let output = match toolchain {
        CToolchain::Msvc { cc, .. } => Command::new(cc)
            .args(flags)
            .arg(format!("/Fo{}", obj.display()))
            .arg(src)
            .arg(format!("/I{}", include_dir.display()))
            .output()?,
        CToolchain::Gcc { cc, .. } => Command::new(cc)
            .args(flags)
            .arg("-o")
            .arg(obj)
            .arg(src)
            .arg(format!("-I{}", include_dir.display()))
            .output()?,
    };
    let tool = match (toolchain, what) {
        (CToolchain::Msvc { .. }, "runtime") => "cl (runtime)",
        (CToolchain::Gcc { .. }, "runtime") => "cc (runtime)",
        (CToolchain::Msvc { .. }, _) => "cl",
        (CToolchain::Gcc { .. }, _) => "cc",
    };
    check_output(tool, &output)
}

/// Cross-process lock protecting the generated C runtime in `runtime/c`.
///
/// A stale lock is recoverable after five minutes, which is well above the
/// normal runtime build time but prevents a killed test process from wedging
/// every later native invocation forever.
struct RuntimeBuildLock {
    path: PathBuf,
}

impl RuntimeBuildLock {
    fn acquire(runtime_c_dir: &Path) -> Result<Self, PipelineError> {
        let path = runtime_c_dir.join(".flux_rt.lock");
        let mut refused_since = None;
        loop {
            match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut file) => {
                    writeln!(file, "pid={}", std::process::id())?;
                    return Ok(Self { path });
                }
                Err(error) => {
                    // Counted from the first refusal in a row: the wait for
                    // another process's build may already have been long.
                    let refused_for = if error.kind() == ErrorKind::PermissionDenied {
                        refused_since.get_or_insert_with(Instant::now).elapsed()
                    } else {
                        refused_since = None;
                        Duration::ZERO
                    };
                    if !lock_is_held(&error, refused_for, cfg!(windows)) {
                        return Err(PipelineError::Io(error));
                    }
                    let stale = fs::metadata(&path)
                        .and_then(|metadata| metadata.modified())
                        .ok()
                        .and_then(|modified| modified.elapsed().ok())
                        .is_some_and(|age| age > Duration::from_secs(5 * 60));
                    if stale {
                        let _ = fs::remove_file(&path);
                        continue;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
    }
}

/// Whether another process has the lock, given the error from creating its file
/// and how long access to it has been refused.
fn lock_is_held(error: &std::io::Error, refused_for: Duration, windows: bool) -> bool {
    match error.kind() {
        ErrorKind::AlreadyExists => true,
        // @KI-405: Windows refuses access to a file that is still being
        // deleted, which is the lock being let go. A folder that can't be
        // written to gives the same error, so this doesn't wait for ever.
        ErrorKind::PermissionDenied => windows && refused_for < Duration::from_secs(10),
        _ => false,
    }
}

impl Drop for RuntimeBuildLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Locate an LLVM tool, searching:
/// 1. `<tool>` on PATH
/// 2. Versioned names on PATH: `<tool>-18`, `<tool>-17`, `<tool>-16`
/// 3. Well-known install directories (Linux, macOS Homebrew, Windows)
fn find_tool(name: &'static str) -> Result<PathBuf, PipelineError> {
    // 1. Exact name on PATH
    if let Some(p) = which(name) {
        return Ok(p);
    }

    // 3. Versioned names on PATH (prefer newest)
    for ver in &["18", "17", "16"] {
        let versioned = format!("{name}-{ver}");
        if let Some(p) = which(&versioned) {
            return Ok(p);
        }
    }

    // 4. Well-known install directories
    let well_known: &[&str] = &[
        // Linux (apt.llvm.org packages)
        "/usr/lib/llvm-18/bin",
        "/usr/lib/llvm-17/bin",
        "/usr/lib/llvm-16/bin",
        // macOS Homebrew (Apple Silicon + Intel)
        "/opt/homebrew/opt/llvm@18/bin",
        "/opt/homebrew/opt/llvm/bin",
        "/usr/local/opt/llvm@18/bin",
        "/usr/local/opt/llvm/bin",
        // Windows (typical LLVM install)
        "C:\\Program Files\\LLVM\\bin",
    ];
    for dir in well_known {
        let candidate = PathBuf::from(dir).join(name);
        if candidate.is_file() {
            return Ok(candidate);
        }
        if cfg!(windows) {
            let candidate_exe = PathBuf::from(dir).join(format!("{name}.exe"));
            if candidate_exe.is_file() {
                return Ok(candidate_exe);
            }
        }
    }

    Err(PipelineError::ToolNotFound {
        tool: name,
        detail: format!(
            "`{name}` not found on PATH or in well-known LLVM directories. \
             Install LLVM (e.g., `apt install llvm-18` or `brew install llvm@18`)."
        ),
    })
}

/// Simple `which`-style lookup.
fn which(name: &str) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{name}.exe"), name.to_string()]
    } else {
        vec![name.to_string()]
    };
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths).find_map(|dir| {
            names.iter().find_map(|n| {
                let candidate = dir.join(n);
                candidate.is_file().then_some(candidate)
            })
        })
    })
}

/// Check subprocess output and return an error if it failed.
fn check_output(tool: &'static str, output: &std::process::Output) -> Result<(), PipelineError> {
    if output.status.success() {
        Ok(())
    } else {
        // MSVC tools (cl, link, lib) write diagnostics to stdout, not stderr.
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let combined =
            if stderr.trim().is_empty() { stdout.into_owned() } else { stderr.into_owned() };
        Err(PipelineError::ToolFailed { tool, exit_code: output.status.code(), stderr: combined })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CToolchain, RuntimeVariant, archive_is_up_to_date, archive_members, choose_staticlib,
        cpu_attributes_in, create_archive, detect_c_toolchain, ensure_runtime_lib, lock_is_held,
        native_build_base_dir, staticlib_candidates, with_function_attributes,
    };
    use std::io::{Error, ErrorKind};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::Duration;

    /// Windows refuses access to a lock file that is still being deleted, for
    /// a moment. A folder that can't be written to refuses it for good.
    #[test]
    fn a_lock_being_let_go_on_windows_is_waited_for_ki405() {
        let (now, later) = (Duration::ZERO, Duration::from_secs(60));
        let refused = Error::from(ErrorKind::PermissionDenied);
        assert!(lock_is_held(&refused, now, true));
        assert!(!lock_is_held(&refused, later, true));
        assert!(!lock_is_held(&refused, now, false));

        let exists = Error::from(ErrorKind::AlreadyExists);
        assert!(lock_is_held(&exists, later, true) && lock_is_held(&exists, later, false));
        assert!(!lock_is_held(&Error::from(ErrorKind::NotFound), now, true));
    }

    /// Without them LLVM inlines no runtime function into Flux code (KI-283).
    #[test]
    fn an_lto_build_names_clangs_cpu_on_every_definition() {
        let clang = "attributes #0 = { nounwind \"target-cpu\"=\"apple-m1\" \
                     \"target-features\"=\"+neon,+v8a\" \"tune-cpu\"=\"x\" }";
        let cpu = cpu_attributes_in(clang);
        assert_eq!(cpu, " \"target-cpu\"=\"apple-m1\" \"target-features\"=\"+neon,+v8a\"");
        assert_eq!(cpu_attributes_in("define void @f() {"), "");

        let ir = "declare void @g()\n\
                  define i64 @f(i64 %a) alwaysinline uwtable personality ptr @p !dbg !4 {\n\
                  \x20 ret i64 %a\n}\n";
        assert_eq!(
            with_function_attributes(ir, " \"target-cpu\"=\"m\""),
            ir.replace("uwtable", "uwtable \"target-cpu\"=\"m\"")
        );
    }

    /// Cargo 1.100 builds into target/<profile>/build/<package>/<hash>/out/ and
    /// has no deps/. A test binary lives in such an out/ directory too.
    #[test]
    fn staticlib_candidates_under_the_build_dir_layout_ki196() {
        let profile = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-scratch")
            .join(format!("flux-staticlib-layout-{}", std::process::id()))
            .join("debug");
        let hashed = profile.join("build").join("flux").join("h1").join("out");
        let tests_out = profile.join("build").join("flux").join("h2").join("out");
        std::fs::create_dir_all(&hashed).expect("hashed dir");
        std::fs::create_dir_all(&tests_out).expect("test binary dir");
        let (hashed_archive, uplifted) = if cfg!(windows) {
            (hashed.join("flux-h1.lib"), profile.join("flux.lib"))
        } else {
            (hashed.join("libflux-h1.a"), profile.join("libflux.a"))
        };
        std::fs::write(&hashed_archive, []).expect("hashed archive");
        std::fs::write(&uplifted, []).expect("uplifted archive");

        let main_exe = profile.join("flux");
        let test_exe = tests_out.join("native_llvm-h2");
        let found = [&main_exe, &test_exe].map(|exe| staticlib_candidates(exe));
        let _ = std::fs::remove_dir_all(profile.parent().unwrap());

        for (exe, result) in [&main_exe, &test_exe].iter().zip(found) {
            let (profile_dir, candidates) = result.expect("candidates");
            assert_eq!(profile_dir, profile, "profile directory for {}", exe.display());
            assert!(
                candidates.contains(&hashed_archive) && candidates.contains(&uplifted),
                "{} found {candidates:?}",
                exe.display()
            );
        }
    }

    /// Each build leaves its archive beside the earlier ones, so the choice
    /// remembered from one build must not outlive it. The check runs once per
    /// build, because it reads hundreds of MB.
    #[test]
    fn a_newer_staticlib_replaces_the_remembered_one_ki309() {
        let profile = native_build_base_dir()
            .join(format!("staticlib_choice_{}", std::process::id()))
            .join("debug");
        let start = std::time::SystemTime::now();
        let build = |hash: &str, seconds: u64, contents: &str| {
            let out = profile.join("build").join("flux").join(hash).join("out");
            std::fs::create_dir_all(&out).expect("out dir");
            let name = if cfg!(windows) { "flux-h.lib" } else { "libflux-h.a" };
            let archive = out.join(name);
            std::fs::write(&archive, contents).expect("archive");
            let file = std::fs::File::options().write(true).open(&archive).expect("archive");
            file.set_modified(start + std::time::Duration::from_secs(seconds)).expect("time");
            archive
        };
        let checks = std::cell::Cell::new(0);
        let choose = || {
            choose_staticlib(&profile.join("flux"), |archive| {
                checks.set(checks.get() + 1);
                std::fs::read_to_string(archive).is_ok_and(|contents| contents == "native")
            })
        };

        let first = build("h1", 1, "native");
        let chosen_first = [choose(), choose()];
        let checks_first = checks.replace(0);

        let second = build("h2", 2, "native");
        let chosen_second = [choose(), choose()];
        let checks_second = checks.replace(0);

        // Built without the native backend: newest, but can't be linked.
        build("h3", 3, "vm only");
        let chosen_third = [choose(), choose()];
        let checks_third = checks.get();
        let _ = std::fs::remove_dir_all(profile.parent().unwrap());

        assert_eq!(chosen_first, [Some(first.clone()), Some(first)]);
        assert_eq!(chosen_second, [Some(second.clone()), Some(second.clone())]);
        assert_eq!(chosen_third, [Some(second.clone()), Some(second)]);
        assert_eq!([checks_first, checks_second, checks_third], [1, 1, 2]);
    }

    /// Compiles a one-function C file to `<dir>/<stem>.o` (`.obj` for `cl`).
    fn compile_member(toolchain: &CToolchain, dir: &Path, stem: &str) -> Option<PathBuf> {
        let src = dir.join(format!("{stem}.c"));
        std::fs::write(&src, format!("int flux_archive_check_{stem}(void) {{ return 1; }}\n"))
            .ok()?;
        let (obj, mut cmd) = match toolchain {
            CToolchain::Gcc { cc, .. } => {
                let obj = dir.join(format!("{stem}.o"));
                let mut cmd = Command::new(cc);
                cmd.arg("-c").arg(&src).arg("-o").arg(&obj);
                (obj, cmd)
            }
            CToolchain::Msvc { cc, .. } => {
                let obj = dir.join(format!("{stem}.obj"));
                let mut cmd = Command::new(cc);
                cmd.args(["/nologo", "/c"]).arg(&src).arg(format!("/Fo{}", obj.display()));
                (obj, cmd)
            }
        };
        cmd.output().ok()?.status.success().then_some(obj)
    }

    #[test]
    fn an_archive_just_built_is_up_to_date() {
        let dir = native_build_base_dir().join(format!("archive_check_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        // Real objects, because Apple's ranlib drops members that are not
        // Mach-O and the archive would list none of them. No C toolchain:
        // nothing to check here.
        let members: Option<Vec<_>> = detect_c_toolchain().ok().and_then(|toolchain| {
            ["a", "b"].iter().map(|stem| compile_member(&toolchain, &dir, stem)).collect()
        });
        let Some(members) = members else {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        let archive = dir.join("libmembers.a");
        if create_archive(&members, &archive).is_err() {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let fresh = archive_is_up_to_date(&members, &archive);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(fresh, "an archive built from these members just now reads as stale");
    }

    /// The C files the runtime is made of, by name. `runtime.c` includes them, and
    /// `test_*.c` are programs of their own.
    fn runtime_c_files(dir: &Path) -> Vec<String> {
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .expect("list the runtime's sources")
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| {
                name.ends_with(".c") && name != "runtime.c" && !name.starts_with("test_")
            })
            .collect();
        files.sort();
        files
    }

    /// A file left out of `runtime.c` would fail much later, as a missing symbol
    /// in the programs that use it.
    #[test]
    fn the_runtime_is_one_file_that_includes_every_other() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime").join("c");
        let runtime = std::fs::read_to_string(dir.join("runtime.c")).expect("read runtime.c");
        let mut included: Vec<String> = runtime
            .lines()
            .filter_map(|line| line.strip_prefix("#include \"")?.strip_suffix('"'))
            .map(str::to_owned)
            .collect();
        included.sort();
        assert_eq!(included, runtime_c_files(&dir));
    }

    /// Built over a library that an older compiler left there, as after
    /// switching branches: `ar` keeps the members it isn't given.
    #[test]
    fn the_runtime_library_holds_one_object_even_over_an_old_library() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime").join("c");
        let dir = native_build_base_dir().join(format!("one_runtime_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        for entry in std::fs::read_dir(&source).expect("list the runtime's sources").flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "c" || ext == "h") {
                std::fs::copy(&path, dir.join(entry.file_name())).expect("copy a source");
            }
        }
        let old = detect_c_toolchain()
            .ok()
            .and_then(|toolchain| compile_member(&toolchain, &dir, "old_member"));
        let Some(old) = old else {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        let library = dir.join(RuntimeVariant::Plain.file_name());
        create_archive(&[old], &library).expect("build the old library");
        let built = ensure_runtime_lib(&dir, RuntimeVariant::Plain);
        let members = archive_members(&library);
        let _ = std::fs::remove_dir_all(&dir);
        built.expect("build the runtime");
        // macOS's `ar` lists the symbol table as a member too.
        let mut objects = members.expect("list the library");
        objects.retain(|name| name.ends_with(".o") || name.ends_with(".obj"));
        assert_eq!(objects.len(), 1, "{objects:?}");
    }

    /// Lowering keeps a program's functions off the runtime's symbols
    /// (KI-383), so it has to know them all.
    #[cfg(unix)]
    #[test]
    fn lowering_knows_every_symbol_the_runtime_defines_ki383() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime").join("c");
        ensure_runtime_lib(&dir, RuntimeVariant::Plain).expect("build the runtime");
        let output = Command::new("nm")
            .arg("-g")
            .arg(dir.join(RuntimeVariant::Plain.file_name()))
            .output()
            .expect("run nm");
        let listing = String::from_utf8_lossy(&output.stdout);
        let defined: Vec<&str> = listing
            .lines()
            .filter_map(|line| {
                let [_address, kind, symbol] = line.split_whitespace().collect::<Vec<_>>()[..]
                else {
                    return None;
                };
                (kind != "U").then(|| symbol.trim_start_matches('_').strip_prefix("flux_"))?
            })
            // A closure entry's name has a dot, which a function's can't.
            .filter(|name| !name.contains('.'))
            .collect();
        assert!(defined.len() > 300, "nm listed only {} symbols", defined.len());
        let unknown: Vec<_> =
            defined.iter().filter(|name| !crate::lir::lower::is_runtime_symbol(name)).collect();
        assert!(unknown.is_empty(), "declare these in flux_rt.h: {unknown:?}");
    }

    #[test]
    fn the_debug_heap_runtime_is_its_own_library() {
        let plain = RuntimeVariant::Plain;
        let debug = RuntimeVariant::DebugHeap;
        assert_eq!((plain.stem(), debug.stem()), ("flux_rt", "flux_rt_debug"));
        if cfg!(windows) {
            assert_eq!(debug.file_name(), "flux_rt_debug.lib");
        } else {
            assert_eq!(debug.file_name(), "libflux_rt_debug.a");
        }
        assert!(plain.defines(false).is_empty());
        assert_eq!(debug.defines(false), ["-DFLUX_DEBUG_HEAP"]);
        assert_eq!(debug.defines(true), ["/DFLUX_DEBUG_HEAP"]);
        assert_ne!(plain.object_suffix(), debug.object_suffix());
    }

    #[test]
    fn the_sanitized_runtime_is_its_own_library_and_links_its_sanitizers() {
        let sanitize = RuntimeVariant::Sanitize;
        assert_eq!(sanitize.stem(), "flux_rt_sanitize");
        assert!(sanitize.defines(false).contains(&"-fsanitize=address,undefined"));
        assert!(sanitize.defines(true).is_empty());
        assert_eq!(sanitize.link_flags(), ["-fsanitize=address,undefined"]);
        assert!(RuntimeVariant::Plain.link_flags().is_empty());
        assert_ne!(sanitize.object_suffix(), RuntimeVariant::DebugHeap.object_suffix());
    }

    #[test]
    fn the_thread_sanitized_runtime_is_a_library_of_its_own() {
        let tsan = RuntimeVariant::Tsan;
        assert_eq!(tsan.stem(), "flux_rt_tsan");
        assert!(tsan.defines(false).contains(&"-fsanitize=thread"));
        assert!(tsan.defines(true).is_empty());
        assert_eq!(tsan.link_flags(), ["-fsanitize=thread"]);
        assert_ne!(tsan.object_suffix(), RuntimeVariant::Sanitize.object_suffix());
    }
}
