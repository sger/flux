//! Starting a program whose modules are all cached, without parsing them.
//!
//! This path only links. When anything isn't as the cache remembers it, it
//! gives up without a word, and the full build finds out what changed,
//! compiles it and reports what is wrong.

use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
};

use crate::{
    bytecode::bytecode_cache::{hash_bytes, hash_cache_key, module_cache::ModuleBytecodeCache},
    compiler::{
        module_interface::{compute_artifact_config_hash, load_interface_header},
        module_linker::{LinkedVmProgram, VmAssemblyContext},
    },
    driver::{
        module_compile::effective_module_strictness,
        pipeline::{
            parallel_shared::{partition_module_batches, progress_name},
            vm::ParallelVmBuild,
        },
        progress::{self, Phase},
        run_program::frontend::ParsedEntry,
        shared::DriverCompileConfig,
    },
    shared::{cache_paths::compiler_build_id, hex, pass_times},
    syntax::module_graph::{ModuleGraph, ModuleKind, ModuleNode, ModuleOutline},
    types::module_interface::InterfaceHeader,
};

pub(crate) struct CachedProgramRequest<'a> {
    pub(crate) entry: &'a ParsedEntry,
    pub(crate) compile: DriverCompileConfig,
}

/// A program linked from cached modules, and the graph they form.
pub(crate) struct CachedProgram {
    pub(crate) graph: ModuleGraph<()>,
    pub(crate) build: ParallelVmBuild,
}

/// A module whose source is the one its interface was built from.
struct RememberedModule {
    header: InterfaceHeader,
    cache_key: [u8; 32],
}

/// Links the program of `request.entry` if every module of it is cached and
/// none has changed.
pub(crate) fn link_cached_program(request: CachedProgramRequest<'_>) -> Option<CachedProgram> {
    let _timer = pass_times::start("cached program");
    let CachedProgramRequest { entry, compile } = request;
    let module_cache = ModuleBytecodeCache::new(entry.cache_layout.vm_dir());
    let entry_kind = ModuleKind::of_program(&entry.program, &entry.interner);
    let config_hash = |kind: ModuleKind| {
        compute_artifact_config_hash(
            effective_module_strictness(kind, entry_kind, compile.strict_mode),
            compile.enable_optimize,
            compile.debug_level,
        )
    };

    // First, because after an edit to the entry file this is what's missing.
    let entry_key = hash_cache_key(&hash_bytes(entry.source.as_bytes()), &config_hash(entry_kind));
    if !module_cache.cache_path(&entry.entry_path, &entry_key).is_file() {
        return None;
    }

    let mut remembered: HashMap<PathBuf, RememberedModule> = HashMap::new();
    let building_graph = pass_times::start("module graph");
    let graph = ModuleGraph::from_outlines(
        &entry.entry_path,
        &entry.program,
        &entry.interner,
        &entry.roots,
        &entry.prelude,
        |path| {
            let header = load_interface_header(entry.cache_layout.interfaces_dir(), path)?;
            let config_hash = config_hash(ModuleKind::of_module_named(&header.module_name));
            let source_hash = hash_bytes(std::fs::read_to_string(path).ok()?.as_bytes());
            if header.source_hash != hex::encode(&source_hash)
                || header.semantic_config_hash != hex::encode(&config_hash)
            {
                return None;
            }
            let outline =
                ModuleOutline { name: header.module_name.clone(), imports: header.imports.clone() };
            let cache_key = hash_cache_key(&source_hash, &config_hash);
            remembered.insert(path.to_path_buf(), RememberedModule { header, cache_key });
            Some(outline)
        },
    )?;
    drop(building_graph);

    let entry_node = graph.entry_node()?;
    let mut linker = VmAssemblyContext::new(entry.interner.clone());
    let mut linked: Vec<&ModuleNode<()>> = Vec::with_capacity(graph.module_count());
    // The order a full build links in.
    for level in graph.topo_levels() {
        for node in partition_module_batches(&level, |node| node.kind).into_iter().flatten() {
            let _timer = pass_times::start_module("compile", &node.path);
            let cache_key = if node.id == entry_node.id {
                &entry_key
            } else {
                let module = remembered.get(&node.path)?;
                let deps = module.header.dependency_fingerprints.iter();
                let deps = deps.map(|dep| (&*dep.source_path, &*dep.interface_fingerprint));
                if !are_the_imports_of(node, deps, &remembered) {
                    return None;
                }
                &module.cache_key
            };
            let (artifact, deps) = module_cache.load_with_unchecked_deps(
                &node.path,
                cache_key,
                compiler_build_id(),
            )?;
            let deps = deps.iter().map(|(path, fingerprint)| (&**path, &**fingerprint));
            if !are_the_imports_of(node, deps, &remembered) {
                return None;
            }
            pass_times::time("link bytecode", || linker.assemble_module(&artifact)).ok()?;
            linked.push(node);
        }
    }

    show_progress(&linked, &remembered);
    let cached_count = linked.len();
    let LinkedVmProgram { bytecode, symbol_table } = linker.finish();
    let build = ParallelVmBuild { bytecode, symbol_table, cached_count, compiled_count: 0 };
    Some(CachedProgram { graph, build })
}

/// Whether `deps`, the interfaces a cached artifact of `node` was built
/// against, are those of the modules it imports now.
fn are_the_imports_of<'a>(
    node: &ModuleNode<()>,
    deps: impl Iterator<Item = (&'a str, &'a str)>,
    remembered: &HashMap<PathBuf, RememberedModule>,
) -> bool {
    let mut built_against: BTreeSet<&Path> = BTreeSet::new();
    for (path, fingerprint) in deps {
        let path = Path::new(path);
        let current = remembered.get(path).map(|module| &*module.header.interface_fingerprint);
        if current != Some(fingerprint) {
            return false;
        }
        built_against.insert(path);
    }
    built_against == node.imports.iter().map(|import| &*import.target_path).collect()
}

/// What a full build prints when it takes every module from the cache.
fn show_progress(linked: &[&ModuleNode<()>], remembered: &HashMap<PathBuf, RememberedModule>) {
    progress::phase(Phase::Compile, linked.len());
    for (index, node) in linked.iter().enumerate() {
        progress::step();
        let name = remembered.get(&node.path).map(|module| module.header.module_name.as_str());
        progress::module(
            &progress::Module {
                number: index + 1,
                total: linked.len(),
                path: &node.path,
                name: &progress_name(name, &node.path),
                declared: None,
                cached: true,
                miss: None,
                changed: None,
            },
            "Compiling",
        );
    }
}
