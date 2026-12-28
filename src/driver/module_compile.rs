#![cfg_attr(not(feature = "llvm"), allow(dead_code))]

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
};

use crate as flux;
use crate::{
    compiler::{Compiler, module_interface::build_interface},
    diagnostics::{Diagnostic, DiagnosticPhase},
    syntax::{
        interner::Interner,
        module_graph::{ModuleKind, ModuleNode},
        program::Program,
    },
    types::module_interface::{DependencyFingerprint, ModuleInterface},
};

use super::frontend::extract_module_name_and_sym;
use super::support::shared::{format_scheme_for_cli, tag_diagnostics};

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub(crate) struct ModuleBuildState {
    pub(crate) old_interface_fingerprint: Option<String>,
    pub(crate) new_interface_fingerprint: Option<String>,
    pub(crate) interface_changed: bool,
    pub(crate) rebuild_required: bool,
    pub(crate) skipped: bool,
}

pub(crate) fn tag_module_diagnostics(
    diags: &mut Vec<Diagnostic>,
    phase: DiagnosticPhase,
    path: &Path,
) {
    tag_diagnostics(diags, phase);
    for diag in diags {
        if diag.file().is_none() {
            diag.set_file(path.to_string_lossy().to_string());
        }
    }
}

pub(crate) fn build_module_compiler(
    node: &ModuleNode,
    nodes_by_path: &HashMap<PathBuf, ModuleNode>,
    loaded_interfaces: &HashMap<PathBuf, ModuleInterface>,
    base_interner: &Interner,
    entry_module_kind: ModuleKind,
    strict_mode: bool,
    is_entry_module: bool,
) -> Compiler {
    let strict_mode = effective_module_strictness(node.kind, entry_module_kind, strict_mode);
    let mut compiler =
        Compiler::new_with_interner(node.path.to_string_lossy().to_string(), base_interner.clone());
    compiler.set_current_module_kind(node.kind);
    compiler.set_strict_require_main(is_entry_module);
    compiler.set_strict_mode(strict_mode);
    note_whole_build(&mut compiler, nodes_by_path);
    for dep in &node.imports {
        if let Some(interface) = loaded_interfaces.get(&dep.target_path) {
            compiler.preload_module_interface(interface);
        }
        if let Some(dep_node) = nodes_by_path.get(&dep.target_path) {
            compiler.preload_dependency_program(&dep_node.program);
        }
    }
    if node.kind != ModuleKind::FlowStdlib {
        for (path, interface) in loaded_interfaces {
            if !node.imports.iter().any(|dep| &dep.target_path == path)
                && nodes_by_path
                    .get(path)
                    .is_some_and(|dep_node| dep_node.kind == ModuleKind::FlowStdlib)
            {
                compiler.preload_module_interface(interface);
            }
        }
        for (path, dep_node) in nodes_by_path {
            if !node.imports.iter().any(|dep| &dep.target_path == path)
                && dep_node.kind == ModuleKind::FlowStdlib
            {
                compiler.preload_dependency_program(&dep_node.program);
            }
        }
    }
    let indirect = indirect_imports(node, nodes_by_path);
    let programs: Vec<&Program> = indirect.iter().map(|module| &module.program).collect();
    compiler.preload_reachable_types(&node.program, &programs);
    // The standard library was preloaded above.
    let interfaces: Vec<&ModuleInterface> = indirect
        .iter()
        .filter(|module| {
            node.kind == ModuleKind::FlowStdlib || module.kind != ModuleKind::FlowStdlib
        })
        .filter_map(|module| loaded_interfaces.get(&module.path))
        .collect();
    compiler.preload_reachable_instances(&interfaces);
    compiler
}

/// The interface of `program`, which `compiler` has just compiled. A program
/// that declares no module has none.
#[allow(clippy::result_large_err)]
pub(crate) fn build_module_interface(
    compiler: &mut Compiler,
    program: &Program,
    source_hash: &[u8; 32],
    semantic_config_hash: &[u8; 32],
    optimize: bool,
    dependency_fingerprints: Vec<DependencyFingerprint>,
) -> Result<Option<ModuleInterface>, Diagnostic> {
    let Some((module_name, module_sym)) = extract_module_name_and_sym(program, &compiler.interner)
    else {
        return Ok(None);
    };
    let runtime_contracts = compiler.exported_runtime_contracts();
    let aether = compiler.lower_aether_report_program(program, optimize)?;
    Ok(Some(build_interface(
        &module_name,
        module_sym,
        source_hash,
        semantic_config_hash,
        aether.as_core(),
        compiler.cached_member_schemes(),
        &runtime_contracts,
        &compiler.module_function_visibility,
        Some(compiler.class_env()),
        dependency_fingerprints,
        &compiler.interner,
        Some(program),
    )))
}

/// The modules `node` reaches through its imports but doesn't import itself,
/// in path order.
fn indirect_imports<'a>(
    node: &ModuleNode,
    nodes_by_path: &'a HashMap<PathBuf, ModuleNode>,
) -> Vec<&'a ModuleNode> {
    let direct: HashSet<&PathBuf> = node.imports.iter().map(|dep| &dep.target_path).collect();
    let mut reached: BTreeSet<&PathBuf> = BTreeSet::new();
    let mut pending: Vec<&PathBuf> = direct.iter().copied().collect();
    while let Some(path) = pending.pop() {
        for dep in nodes_by_path.get(path).into_iter().flat_map(|module| &module.imports) {
            if reached.insert(&dep.target_path) {
                pending.push(&dep.target_path);
            }
        }
    }
    reached
        .into_iter()
        .filter(|path| !direct.contains(path) && **path != node.path)
        .filter_map(|path| nodes_by_path.get(path))
        .collect()
}

/// Tells `compiler` what it takes from every module of the build, imported or
/// not, in path order so that the result never depends on a map's order.
fn note_whole_build(compiler: &mut Compiler, nodes_by_path: &HashMap<PathBuf, ModuleNode>) {
    let mut nodes: Vec<&ModuleNode> = nodes_by_path.values().collect();
    nodes.sort_by(|a, b| a.path.cmp(&b.path));
    for node in nodes {
        compiler.note_native_constructors(&node.program);
        compiler.note_private_types(&node.program);
    }
}

pub(crate) fn effective_module_strictness(
    module_kind: ModuleKind,
    entry_module_kind: ModuleKind,
    strict_mode: bool,
) -> bool {
    if module_kind == ModuleKind::FlowStdlib && entry_module_kind != ModuleKind::FlowStdlib {
        false
    } else {
        strict_mode
    }
}

/// Grouped inputs for replaying module diagnostics through a fresh compiler instance.
pub(crate) struct ModuleReplayRequest<'a> {
    pub(crate) node: &'a ModuleNode,
    pub(crate) nodes_by_path: &'a HashMap<PathBuf, ModuleNode>,
    pub(crate) loaded_interfaces: &'a HashMap<PathBuf, ModuleInterface>,
    pub(crate) base_interner: &'a Interner,
    pub(crate) entry_module_kind: ModuleKind,
    pub(crate) strict_mode: bool,
    pub(crate) enable_optimize: bool,
    pub(crate) enable_analyze: bool,
    /// The run's debug level: under `-g` the VM compiles on another path,
    /// which can report errors the default path does not.
    pub(crate) debug_level: crate::debuginfo::DebugLevel,
}

/// Replays module compilation to reconstruct diagnostics after parallel work.
pub(crate) fn replay_module_diagnostics(request: ModuleReplayRequest<'_>) -> Vec<Diagnostic> {
    let mut compiler = build_module_compiler(
        request.node,
        request.nodes_by_path,
        request.loaded_interfaces,
        request.base_interner,
        request.entry_module_kind,
        request.strict_mode,
        false,
    );
    compiler.set_debug_level(request.debug_level);
    let compile_result = compiler.compile_with_opts(
        &request.node.program,
        request.enable_optimize,
        request.enable_analyze,
    );
    let mut diagnostics = compiler.take_warnings();
    tag_module_diagnostics(&mut diagnostics, DiagnosticPhase::Validation, &request.node.path);
    if let Err(mut diags) = compile_result {
        tag_module_diagnostics(&mut diags, DiagnosticPhase::TypeCheck, &request.node.path);
        diagnostics.extend(diags);
    }
    diagnostics
}

pub(crate) fn log_interface_diff(
    old: &flux::types::module_interface::ModuleInterface,
    new: &flux::types::module_interface::ModuleInterface,
    interner: &crate::syntax::interner::Interner,
) {
    for name in new.schemes.keys() {
        if !old.schemes.contains_key(name) {
            eprintln!(
                "  + public {}: {}",
                name,
                format_scheme_for_cli(interner, &new.schemes[name])
            );
        }
    }
    for name in old.schemes.keys() {
        if !new.schemes.contains_key(name) {
            eprintln!("  - public {}", name);
        }
    }
    for (name, new_scheme) in &new.schemes {
        if let Some(old_scheme) = old.schemes.get(name)
            && old_scheme != new_scheme
        {
            eprintln!(
                "  ~ public {}: {} -> {}",
                name,
                format_scheme_for_cli(interner, old_scheme),
                format_scheme_for_cli(interner, new_scheme)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::effective_module_strictness;
    use crate::syntax::module_graph::ModuleKind;

    #[test]
    fn user_entry_disables_strictness_for_flow_stdlib_dependencies() {
        let strictness =
            effective_module_strictness(ModuleKind::FlowStdlib, ModuleKind::User, true);

        assert!(!strictness);
    }

    #[test]
    fn flow_entry_preserves_strictness_for_flow_stdlib_modules() {
        let strictness =
            effective_module_strictness(ModuleKind::FlowStdlib, ModuleKind::FlowStdlib, true);

        assert!(strictness);
    }
}
