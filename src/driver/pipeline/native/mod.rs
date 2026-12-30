//! Native backend pipeline entrypoints and runtime-support helpers.

#![cfg_attr(not(feature = "llvm"), allow(dead_code, unused_imports))]

use std::path::{Path, PathBuf};

#[cfg(feature = "llvm")]
use crate::{
    bytecode::bytecode_cache::hash_bytes,
    lir::{
        LirProgram,
        emit_llvm::{emit_llvm_module_with_options, emit_user_ctor_name_helper},
    },
    llvm::{
        LlvmModule,
        pipeline::{RuntimeVariant, ensure_runtime_lib},
        render_module, target,
    },
    shared::hex,
};
use crate::{
    diagnostics::Diagnostic,
    shared::cache_paths::CacheLayout,
    syntax::{interner::Interner, module_graph::ModuleGraph},
};
#[cfg(feature = "llvm")]
use std::collections::BTreeSet;

#[cfg(feature = "llvm")]
pub(crate) mod constructors;
#[cfg(feature = "llvm")]
mod parallel;

/// Returns runtime library candidate directories in lookup order.
fn runtime_lib_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(Path::to_path_buf);
        for _ in 0..5 {
            if let Some(ref d) = dir {
                candidates.push(d.join("runtime").join("c"));
                dir = d.parent().map(Path::to_path_buf);
            }
        }
    }
    candidates.push(PathBuf::from("runtime/c"));
    candidates
}

/// Locates a built native runtime library directory if one is available,
/// building the `variant` of the runtime there first.
#[cfg(feature = "llvm")]
pub(crate) fn locate_runtime_lib_dir(variant: RuntimeVariant) -> Option<std::path::PathBuf> {
    let candidates = runtime_lib_candidates();
    for candidate in &candidates {
        if candidate.join("flux_rt.h").exists() {
            if let Err(e) = ensure_runtime_lib(candidate, variant) {
                eprintln!("Warning: failed to build C runtime: {e}");
            }
            if candidate.join(variant.file_name()).exists() {
                return Some(candidate.clone());
            }
        }
    }
    None
}

#[cfg(feature = "llvm")]
/// A unique scratch directory for uncached native artifacts, **inside the project
/// build tree** (`<cache_root>/native/scratch/…`) rather than the system temp dir.
/// A freshly-built, unsigned executable launched from `%TEMP%` is a heavily-weighted
/// malware-dropper heuristic that makes Windows Defender flag every native build
/// (`Trojan:Win32/Wacatac.B!ml`); keeping artifacts under the project's build dir
/// avoids that signal. Still unique per compile (pid + timestamp) to stay
/// collision-safe across parallel/concurrent builds.
fn native_temp_dir(cache_layout: &CacheLayout) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    cache_layout.native_dir().join("scratch").join(format!(
        "flux_native_{}_{}",
        std::process::id(),
        stamp
    ))
}

#[cfg(feature = "llvm")]
/// Compiles `ll_text` to the kind of object this build links.
fn compile_object(
    cache_layout: &CacheLayout,
    ll_text: &str,
    object_path: &Path,
    enable_optimize: bool,
) -> Result<(), crate::llvm::pipeline::PipelineError> {
    let _timer = crate::shared::pass_times::start("compile object");
    let opt_level = if enable_optimize { 2 } else { 0 };
    if cache_layout.is_lto() {
        crate::llvm::pipeline::compile_ir_to_lto_object(ll_text, object_path, opt_level)
    } else {
        crate::llvm::pipeline::compile_ir_to_object(ll_text, object_path, opt_level)
    }
}

#[cfg(feature = "llvm")]
/// Builds or reuses the shared native support object used by native linking.
pub(crate) fn compile_native_support_object(
    cache_layout: &CacheLayout,
    no_cache: bool,
    enable_optimize: bool,
) -> Result<PathBuf, String> {
    let object_path = if no_cache {
        let dir = native_temp_dir(cache_layout);
        let _ = std::fs::create_dir_all(&dir);
        dir.join(if cfg!(windows) { "flux_support.obj" } else { "flux_support.o" })
    } else {
        let _ = std::fs::create_dir_all(cache_layout.native_dir());
        // @KI-197: one name for the cached object, keyed by the build id.
        crate::llvm::module_cache::support_object_path(cache_layout, enable_optimize)
    };

    if !no_cache && object_path.exists() {
        return Ok(object_path);
    }

    let lir = LirProgram::new();
    let mut llvm_module = emit_llvm_module_with_options(&lir, true, false);
    llvm_module.target_triple = Some(target::host_triple());
    llvm_module.data_layout = target::host_data_layout();
    let ll_text = render_module(&llvm_module);
    compile_object(cache_layout, &ll_text, &object_path, enable_optimize)
        .map_err(|err| format!("native support object compilation failed: {err}"))?;
    Ok(object_path)
}

#[cfg(feature = "llvm")]
/// Builds or reuses the object with what belongs to one program: the hash a
/// tape names it by (`flux_program_hash`, proposal 0188 S9b), so the program
/// writes and checks tapes without the driver, and the names of its
/// `constructors`, which the runtime prints. Linked into every native program.
pub(crate) fn compile_program_object(
    cache_layout: &CacheLayout,
    no_cache: bool,
    program_hash: &str,
    constructors: &BTreeSet<String>,
) -> Result<PathBuf, String> {
    let mut module = LlvmModule::new();
    module.target_triple = Some(target::host_triple());
    module.data_layout = target::host_data_layout();
    emit_user_ctor_name_helper(&mut module, constructors);
    let mut ll_text = render_module(&module);
    ll_text.push_str(&format!(
        "\n@flux_program_hash = constant [{} x i8] c\"{program_hash}\\00\", align 1\n",
        program_hash.len() + 1,
    ));

    // Named by all it holds: the program hash alone covers neither the
    // standard library's constructors nor the compiler that made the tags.
    let digest = hex::encode(&hash_bytes(ll_text.as_bytes()));
    let name =
        format!("flux_program_{}.{}", &digest[..16], if cfg!(windows) { "obj" } else { "o" });
    let dir = if no_cache {
        native_temp_dir(cache_layout)
    } else {
        cache_layout.native_dir().join("program_hash")
    };
    let _ = std::fs::create_dir_all(&dir);
    let object_path = dir.join(name);
    if !no_cache && object_path.exists() {
        return Ok(object_path);
    }
    compile_object(cache_layout, &ll_text, &object_path, false)
        .map_err(|err| format!("native program object compilation failed: {err}"))?;
    Ok(object_path)
}

#[cfg(feature = "llvm")]
/// Grouped inputs for native parallel module compilation.
pub(crate) struct NativeParallelCompileRequest<'a> {
    pub(crate) graph: &'a ModuleGraph,
    pub(crate) cache_layout: &'a CacheLayout,
    pub(crate) no_cache: bool,
    pub(crate) strict_mode: bool,
    pub(crate) enable_optimize: bool,
    pub(crate) enable_analyze: bool,
    pub(crate) debug_level: crate::debuginfo::DebugLevel,
    pub(crate) base_interner: &'a Interner,
}

#[cfg(feature = "llvm")]
/// Compiles a module graph into per-module native objects in dependency order.
pub(crate) fn compile_native_modules_parallel(
    request: NativeParallelCompileRequest<'_>,
    all_diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<PathBuf>, String> {
    parallel::compile_native_modules_parallel(request, all_diagnostics)
}

#[cfg(test)]
mod tests {
    use super::runtime_lib_candidates;

    #[test]
    fn runtime_lib_candidates_include_repo_relative_fallback() {
        let candidates = runtime_lib_candidates();

        assert!(candidates.iter().any(|candidate| candidate == std::path::Path::new("runtime/c")));
    }

    #[cfg(feature = "llvm")]
    #[test]
    fn native_temp_dir_is_project_relative_with_flux_native_prefix() {
        use crate::shared::cache_paths::resolve_cache_layout;
        let layout = resolve_cache_layout(
            std::path::Path::new("prog.flx"),
            Some(std::path::Path::new("build-cache")),
            &[0; 32],
        );
        let dir = super::native_temp_dir(&layout);
        let name = dir.file_name().and_then(|name| name.to_str()).unwrap_or("");

        assert!(name.starts_with("flux_native_"));
        // Must live under the project build tree, never the system temp dir — a
        // fresh unsigned exe under %TEMP% trips Windows Defender's dropper heuristic.
        assert!(
            !dir.starts_with(std::env::temp_dir()),
            "native scratch must not be under %TEMP%: {dir:?}"
        );
        assert!(dir.to_string_lossy().contains("native"));
    }
}
