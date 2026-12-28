//! Internal implementation of the parallel native module compilation pipeline.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use crate::{
    bytecode::bytecode_cache::hash_bytes,
    compiler::module_interface::{
        compute_artifact_config_hash, compute_semantic_config_hash, load_cached_interface,
    },
    diagnostics::{Diagnostic, DiagnosticPhase},
    llvm::{
        module_cache::{NativeModuleCache, compute_native_cache_key},
        render_module, target,
    },
    shared::cache_paths::{self, CacheLayout},
    syntax::{
        Identifier,
        interner::Interner,
        module_graph::{ModuleGraph, ModuleKind, ModuleNode},
    },
    types::module_interface::ModuleInterface,
};
use rayon::prelude::*;

use super::{
    NativeParallelCompileRequest, compile_object,
    constructors::{clashes_in_layout_of, layout_clashes},
    native_temp_dir,
};
use crate::driver::progress::{self, Phase};
use crate::driver::{
    module_compile::{
        build_module_compiler, build_module_interface, effective_module_strictness,
        tag_module_diagnostics,
    },
    pipeline::parallel_shared::{
        ParallelReplayRequest, collect_dependency_fingerprints, dependency_changed_paths,
        filter_non_error_diagnostics, interfaces_changed, load_cached_interfaces_for_graph,
        partition_module_batches, progress_name, replay_module_diagnostics_for,
        save_interface_if_enabled, sort_by_path,
    },
};

#[derive(Debug)]
/// Result of compiling or loading a single module during native parallel lowering.
struct NativeParallelModuleResult {
    path: PathBuf,
    object_path: PathBuf,
    compile_failed: bool,
    error_message: Option<String>,
    interface: Option<ModuleInterface>,
    skipped: bool,
    interface_changed: bool,
    miss_reason: Option<String>,
}

fn native_cache_hit_is_usable(
    interface_present: bool,
    _module_kind: ModuleKind,
    is_entry_module: bool,
) -> bool {
    // The entry module is never imported by another module, so it has no
    // interface to load. Its native object is still fully reusable between
    // the per-test child processes used by the native test runner.
    interface_present || is_entry_module
}

fn native_miss_reason(
    no_cache: bool,
    force_rebuild: bool,
    validation_error: Option<String>,
) -> Option<String> {
    if no_cache {
        None
    } else if force_rebuild {
        Some("dependency interface changed".to_string())
    } else {
        validation_error
    }
}

/// Grouped inputs used to compile a single native module inside a parallel batch.
struct NativeModuleCompileRequest<'a> {
    node: &'a ModuleNode,
    is_entry_module: bool,
    entry_module_kind: ModuleKind,
    nodes_by_path: &'a HashMap<PathBuf, ModuleNode>,
    loaded_interfaces: &'a HashMap<PathBuf, ModuleInterface>,
    cache_layout: &'a CacheLayout,
    no_cache: bool,
    force_rebuild: bool,
    strict_mode: bool,
    enable_optimize: bool,
    enable_analyze: bool,
    debug_level: crate::debuginfo::DebugLevel,
    base_interner: &'a Interner,
    /// The program's constructors whose Float fields can't be stored raw.
    layout_clashes: &'a HashSet<Identifier>,
}

fn compile_parallel_native_module(
    request: NativeModuleCompileRequest<'_>,
) -> NativeParallelModuleResult {
    let node = request.node;
    let module_source = std::fs::read_to_string(&node.path).unwrap_or_default();
    let source_hash = hash_bytes(module_source.as_bytes());
    let strict_mode =
        effective_module_strictness(node.kind, request.entry_module_kind, request.strict_mode);
    let semantic_config_hash = compute_semantic_config_hash(strict_mode, request.enable_optimize);
    let artifact_config_hash =
        compute_artifact_config_hash(strict_mode, request.enable_optimize, request.debug_level);
    let cache_key = compute_native_cache_key(
        &source_hash,
        &artifact_config_hash,
        &clashes_in_layout_of(
            node,
            request.nodes_by_path,
            request.layout_clashes,
            request.base_interner,
        ),
    );

    let native_miss_reason = if !request.no_cache && !request.force_rebuild {
        let native_cache = NativeModuleCache::new(request.cache_layout.native_dir());
        match native_cache.validate(&node.path, &cache_key, request.cache_layout.interfaces_dir()) {
            Ok(object_path) => {
                let interface =
                    load_cached_interface(request.cache_layout.interfaces_dir(), &node.path).ok();
                if native_cache_hit_is_usable(
                    interface.is_some(),
                    node.kind,
                    request.is_entry_module,
                ) {
                    return NativeParallelModuleResult {
                        path: node.path.clone(),
                        object_path,
                        compile_failed: false,
                        error_message: None,
                        interface,
                        skipped: true,
                        interface_changed: false,
                        miss_reason: None,
                    };
                }
                Some("interface missing for library module".to_string())
            }
            Err(err) => Some(err.message()),
        }
    } else {
        native_miss_reason(request.no_cache, request.force_rebuild, None)
    };

    let mut compiler = build_module_compiler(
        node,
        request.nodes_by_path,
        request.loaded_interfaces,
        request.base_interner,
        request.entry_module_kind,
        request.strict_mode,
        false,
    );
    compiler.set_debug_level(request.debug_level);
    compiler.set_file_path(node.path.to_string_lossy().to_string());

    let compile_result =
        compiler.compile_with_opts(&node.program, request.enable_optimize, request.enable_analyze);
    let _ = compiler.take_warnings();
    if let Err(mut diags) = compile_result {
        tag_module_diagnostics(&mut diags, DiagnosticPhase::TypeCheck, &node.path);
        return NativeParallelModuleResult {
            path: node.path.clone(),
            object_path: PathBuf::new(),
            compile_failed: true,
            error_message: None,
            interface: None,
            skipped: false,
            interface_changed: true,
            miss_reason: native_miss_reason,
        };
    }

    let llvm_module = match compiler.lower_to_lir_llvm_module_per_module(
        &node.program,
        request.enable_optimize,
        request.is_entry_module,
    ) {
        Ok(module) => module,
        Err(mut diag) => {
            diag.set_file(node.path.to_string_lossy().to_string());
            return NativeParallelModuleResult {
                path: node.path.clone(),
                object_path: PathBuf::new(),
                compile_failed: true,
                error_message: Some(match diag.message() {
                    Some(message) => format!(
                        "native lowering failed for {}: {}: {}",
                        node.path.display(),
                        diag.title(),
                        message
                    ),
                    None => format!(
                        "native lowering failed for {}: {}",
                        node.path.display(),
                        diag.title()
                    ),
                }),
                interface: None,
                skipped: false,
                interface_changed: true,
                miss_reason: native_miss_reason,
            };
        }
    };

    let mut llvm_module = llvm_module;
    llvm_module.target_triple = Some(target::host_triple());
    llvm_module.data_layout = target::host_data_layout();
    let ll_text = render_module(&llvm_module);

    let dependency_fingerprints =
        collect_dependency_fingerprints(&node.imports, request.loaded_interfaces);

    let native_cache = NativeModuleCache::new(request.cache_layout.native_dir());
    let object_path = if request.no_cache {
        let dir = native_temp_dir(request.cache_layout);
        let _ = std::fs::create_dir_all(&dir);
        dir.join(cache_paths::cache_key_filename(
            &node.path,
            &cache_key,
            if cfg!(windows) { "obj" } else { "o" },
        ))
    } else {
        match native_cache.store(
            &node.path,
            &cache_key,
            dependency_fingerprints.clone(),
            request.enable_optimize,
        ) {
            Ok(path) => path,
            Err(_) => request.cache_layout.native_dir().join(cache_paths::cache_key_filename(
                &node.path,
                &cache_key,
                if cfg!(windows) { "obj" } else { "o" },
            )),
        }
    };

    if let Err(err) =
        compile_object(request.cache_layout, &ll_text, &object_path, request.enable_optimize)
    {
        return NativeParallelModuleResult {
            path: node.path.clone(),
            object_path: PathBuf::new(),
            compile_failed: true,
            error_message: Some(format!(
                "native module compilation failed for {}: {err}",
                node.path.display()
            )),
            interface: None,
            skipped: false,
            interface_changed: true,
            miss_reason: native_miss_reason,
        };
    }

    let interface = build_module_interface(
        &mut compiler,
        &node.program,
        &source_hash,
        &semantic_config_hash,
        dependency_fingerprints,
    )
    .ok()
    .flatten();

    let interface_changed =
        interfaces_changed(request.loaded_interfaces.get(&node.path), interface.as_ref());

    NativeParallelModuleResult {
        path: node.path.clone(),
        object_path,
        compile_failed: false,
        error_message: None,
        interface,
        skipped: false,
        interface_changed,
        miss_reason: native_miss_reason,
    }
}

struct NativeParallelBuildState {
    loaded_interfaces: HashMap<PathBuf, ModuleInterface>,
    object_paths: Vec<PathBuf>,
    interface_changed_modules: HashSet<PathBuf>,
    completed_modules: usize,
    total_modules: usize,
}

impl NativeParallelBuildState {
    fn new(
        graph: &ModuleGraph,
        cache_layout: &CacheLayout,
        no_cache: bool,
    ) -> NativeParallelBuildState {
        let loaded_interfaces = if no_cache {
            HashMap::new()
        } else {
            load_cached_interfaces_for_graph(graph, cache_layout.interfaces_dir())
        };

        NativeParallelBuildState {
            loaded_interfaces,
            object_paths: Vec::new(),
            interface_changed_modules: HashSet::new(),
            completed_modules: 0,
            total_modules: graph.topo_order().len(),
        }
    }

    fn record_progress(&mut self, result: &NativeParallelModuleResult) {
        self.completed_modules += 1;
        let interface = result.interface.as_ref();
        progress::module(
            &progress::Module {
                number: self.completed_modules,
                total: self.total_modules,
                path: &result.path,
                name: &progress_name(interface.map(|i| i.module_name.as_str()), &result.path),
                declared: None,
                cached: result.skipped,
                miss: result.miss_reason.as_deref(),
                changed: None,
            },
            "Linking",
        );
    }
}

/// Grouped inputs used to serially apply one native parallel compilation result.
struct NativeResultContext<'a> {
    nodes_by_path: &'a HashMap<PathBuf, ModuleNode>,
    build_state: &'a mut NativeParallelBuildState,
    cache_layout: &'a CacheLayout,
    no_cache: bool,
    base_interner: &'a Interner,
    entry_module_kind: ModuleKind,
    strict_mode: bool,
    enable_optimize: bool,
    enable_analyze: bool,
    debug_level: crate::debuginfo::DebugLevel,
    all_diagnostics: &'a mut Vec<Diagnostic>,
}

fn handle_native_result(
    result: NativeParallelModuleResult,
    context: NativeResultContext<'_>,
) -> Result<(), String> {
    let NativeResultContext {
        nodes_by_path,
        build_state,
        cache_layout,
        no_cache,
        base_interner,
        entry_module_kind,
        strict_mode,
        enable_optimize,
        enable_analyze,
        debug_level,
        all_diagnostics,
    } = context;
    if result.compile_failed {
        if let Some(node) = nodes_by_path.get(&result.path) {
            all_diagnostics.extend(replay_module_diagnostics_for(ParallelReplayRequest {
                node,
                loaded_interfaces: &build_state.loaded_interfaces,
                nodes_by_path,
                base_interner,
                entry_module_kind,
                strict_mode,
                enable_optimize,
                enable_analyze,
                debug_level,
            }));
        }
        return Err(result.error_message.unwrap_or_else(|| {
            format!("native module compilation failed for {}", result.path.display())
        }));
    }

    if !result.skipped
        && let Some(node) = nodes_by_path.get(&result.path)
    {
        let replayed = replay_module_diagnostics_for(ParallelReplayRequest {
            node,
            loaded_interfaces: &build_state.loaded_interfaces,
            nodes_by_path,
            base_interner,
            entry_module_kind,
            strict_mode,
            enable_optimize,
            enable_analyze,
            debug_level,
        });
        all_diagnostics.extend(filter_non_error_diagnostics(replayed));
    }

    build_state.record_progress(&result);
    if result.interface_changed {
        build_state.interface_changed_modules.insert(result.path.clone());
    }
    if let Some(interface) = result.interface {
        if !result.skipped {
            save_interface_if_enabled(
                no_cache,
                cache_layout.interfaces_dir(),
                &result.path,
                Some(&interface),
            );
        }
        build_state.loaded_interfaces.insert(result.path.clone(), interface);
    }
    build_state.object_paths.push(result.object_path);
    Ok(())
}

/// Compiles a module graph into native object files using parallel per-level batches.
pub(crate) fn compile_native_modules_parallel(
    request: NativeParallelCompileRequest<'_>,
    all_diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<PathBuf>, String> {
    let NativeParallelCompileRequest {
        graph,
        cache_layout,
        no_cache,
        strict_mode,
        enable_optimize,
        enable_analyze,
        debug_level,
        base_interner,
    } = request;
    let entry_path = graph
        .entry_node()
        .map(|node| node.path.clone())
        .ok_or_else(|| "native module graph is missing an entry node".to_string())?;
    let entry_module_kind = graph.entry_node().map(|node| node.kind).unwrap_or_default();
    let nodes_by_path: HashMap<PathBuf, ModuleNode> =
        graph.topo_order().into_iter().map(|node| (node.path.clone(), node.clone())).collect();
    let layout_clashes = layout_clashes(&nodes_by_path, base_interner);
    let mut build_state = NativeParallelBuildState::new(graph, cache_layout, no_cache);
    progress::phase(Phase::Codegen, build_state.total_modules);

    for level in graph.topo_levels() {
        let batches = partition_module_batches(&level, |node: &&ModuleNode| node.kind);

        for batch in batches {
            let force_rebuild_paths = dependency_changed_paths(
                &batch,
                |node| &node.path,
                |node| {
                    node.imports
                        .iter()
                        .any(|dep| build_state.interface_changed_modules.contains(&dep.target_path))
                },
            );

            let mut results: Vec<_> = batch
                .par_iter()
                .map(|node| {
                    let result = compile_parallel_native_module(NativeModuleCompileRequest {
                        node,
                        is_entry_module: node.path == entry_path,
                        entry_module_kind,
                        nodes_by_path: &nodes_by_path,
                        loaded_interfaces: &build_state.loaded_interfaces,
                        cache_layout,
                        no_cache,
                        force_rebuild: force_rebuild_paths.contains(&node.path),
                        strict_mode,
                        enable_optimize,
                        enable_analyze,
                        debug_level,
                        base_interner,
                        layout_clashes: &layout_clashes,
                    });
                    progress::step();
                    result
                })
                .collect();
            sort_by_path(&mut results, |result| &result.path);

            for result in results {
                if !nodes_by_path.contains_key(&result.path) {
                    return Err(format!(
                        "missing native module graph node for {}",
                        result.path.display()
                    ));
                }
                handle_native_result(
                    result,
                    NativeResultContext {
                        nodes_by_path: &nodes_by_path,
                        build_state: &mut build_state,
                        cache_layout,
                        no_cache,
                        base_interner,
                        entry_module_kind,
                        strict_mode,
                        enable_optimize,
                        enable_analyze,
                        debug_level,
                        all_diagnostics,
                    },
                )?;
            }
        }
    }

    build_state.object_paths.sort();
    Ok(build_state.object_paths)
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, path::Path};

    use super::{
        NativeParallelBuildState, NativeParallelModuleResult, NativeResultContext,
        handle_native_result, native_cache_hit_is_usable, native_miss_reason,
    };
    use crate::{
        core::lower_ast::count_lowerings,
        shared::cache_paths::resolve_cache_layout,
        syntax::{
            interner::Interner,
            lexer::Lexer,
            module_graph::{ModuleGraph, ModuleKind},
            parser::Parser,
        },
    };

    #[test]
    fn a_compiled_module_is_not_compiled_again_for_its_warnings() {
        let path = Path::new("compiled.flx");
        let mut parser = Parser::new(Lexer::new_with_interner("fn main() { 1 }", Interner::new()));
        let program = parser.parse_program();
        let built =
            ModuleGraph::build_with_entry_and_roots(path, &program, parser.take_interner(), &[]);
        let node = built.graph.entry_node().expect("the graph has its entry").clone();
        let nodes_by_path = HashMap::from([(node.path.clone(), node.clone())]);
        let cache_layout = resolve_cache_layout(path, None, &[0; 32]);
        let mut build_state = NativeParallelBuildState::new(&built.graph, &cache_layout, true);
        let mut all_diagnostics = Vec::new();

        let result = NativeParallelModuleResult {
            path: node.path.clone(),
            object_path: "compiled.o".into(),
            compile_failed: false,
            error_message: None,
            interface: None,
            skipped: false,
            interface_changed: false,
            miss_reason: None,
        };
        let context = NativeResultContext {
            nodes_by_path: &nodes_by_path,
            build_state: &mut build_state,
            cache_layout: &cache_layout,
            no_cache: true,
            base_interner: &built.interner,
            entry_module_kind: ModuleKind::User,
            strict_mode: false,
            enable_optimize: false,
            enable_analyze: false,
            debug_level: Default::default(),
            all_diagnostics: &mut all_diagnostics,
        };
        let (lowerings, handled) = count_lowerings(|| handle_native_result(result, context));

        handled.unwrap();
        assert_eq!(lowerings, 0);
    }

    #[test]
    fn native_cache_hit_requires_interface_except_for_entry_module() {
        assert!(native_cache_hit_is_usable(true, ModuleKind::FlowStdlib, false));
        assert!(!native_cache_hit_is_usable(false, ModuleKind::FlowStdlib, false));
        assert!(native_cache_hit_is_usable(true, ModuleKind::User, false));
        assert!(!native_cache_hit_is_usable(false, ModuleKind::User, false));
        assert!(native_cache_hit_is_usable(false, ModuleKind::User, true));
    }

    #[test]
    fn native_miss_reason_respects_no_cache_and_force_rebuild() {
        assert_eq!(native_miss_reason(true, false, Some("stale".into())), None);
        assert_eq!(
            native_miss_reason(false, true, Some("stale".into())),
            Some("dependency interface changed".to_string())
        );
        assert_eq!(
            native_miss_reason(false, false, Some("stale".into())),
            Some("stale".to_string())
        );
        assert_eq!(native_miss_reason(false, false, None), None);
    }
}
