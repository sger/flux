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
    let _timer = crate::shared::pass_times::start("load imports");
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
/// that declares no module has none. `imports` are the names of the modules it
/// imports.
#[allow(clippy::result_large_err)]
pub(crate) fn build_module_interface(
    compiler: &mut Compiler,
    program: &Program,
    source_hash: &[u8; 32],
    semantic_config_hash: &[u8; 32],
    dependency_fingerprints: Vec<DependencyFingerprint>,
    imports: Vec<String>,
) -> Result<Option<ModuleInterface>, Diagnostic> {
    let Some((module_name, module_sym)) = extract_module_name_and_sym(program, &compiler.interner)
    else {
        return Ok(None);
    };
    let runtime_contracts = compiler.exported_runtime_contracts();
    let core = compiler.core_for_interface(program)?;
    let mut interface = build_interface(
        &module_name,
        module_sym,
        source_hash,
        semantic_config_hash,
        &core,
        compiler.cached_member_schemes(),
        &runtime_contracts,
        &compiler.module_function_visibility,
        Some(compiler.class_env()),
        dependency_fingerprints,
        &compiler.interner,
        Some(program),
    );
    interface.imports = imports;
    Ok(Some(interface))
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
    let _timer = crate::shared::pass_times::start_module("replay diagnostics", &request.node.path);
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
    use super::{build_module_interface, effective_module_strictness};
    use crate::{
        aether::borrow_infer::BorrowMode,
        compiler::Compiler,
        core::lower_ast::count_lowerings,
        syntax::{
            interner::Interner, lexer::Lexer, module_graph::ModuleKind, parser::Parser,
            program::Program,
        },
        types::module_interface::ModuleInterface,
    };

    const LIB: &str = "module Lib {\n    \
        public fn size(xs: Array<Int>) -> Int { len(xs) }\n}\n";
    const MID: &str = "import Lib\nmodule Mid {\n    \
        public fn twice(xs: Array<Int>) -> Int { Lib.size(xs) + Lib.size(xs) }\n}\n";

    fn parse(source: &str, interner: Interner) -> (Program, Interner) {
        let mut parser = Parser::new(Lexer::new_with_interner(source, interner));
        let program = parser.parse_program();
        assert!(parser.errors.is_empty(), "{:?}", parser.errors);
        (program, parser.take_interner())
    }

    /// The interface of the module just compiled, and how many times building
    /// it lowered the module to Core.
    fn interface_of(compiler: &mut Compiler, program: &Program) -> (usize, ModuleInterface) {
        let (lowerings, interface) = count_lowerings(|| {
            build_module_interface(compiler, program, &[0; 32], &[0; 32], Vec::new(), Vec::new())
                .unwrap()
        });
        (lowerings, interface.expect("the program declares a module"))
    }

    fn compile(program: &Program, interner: Interner, imports: &[&ModuleInterface]) -> Compiler {
        let mut compiler = Compiler::new_with_interner("test.flx".to_string(), interner);
        for interface in imports {
            compiler.preload_module_interface(interface);
        }
        compiler.compile_with_opts(program, false, false).unwrap();
        compiler
    }

    #[test]
    fn build_module_interface_lowers_nothing_after_a_vm_compile() {
        let (program, interner) = parse(LIB, Interner::new());
        let mut compiler = compile(&program, interner, &[]);
        assert_eq!(interface_of(&mut compiler, &program).0, 0);
    }

    #[cfg(feature = "llvm")]
    #[test]
    fn build_module_interface_lowers_nothing_after_a_native_compile() {
        let (program, interner) = parse(LIB, Interner::new());
        let mut compiler = compile(&program, interner, &[]);
        compiler.lower_to_lir_llvm_module_per_module(&program, false, false).unwrap();
        assert_eq!(interface_of(&mut compiler, &program).0, 0);
    }

    /// `Num` stores its Float raw, so `number` only reads the box it is given.
    #[test]
    fn build_module_interface_borrows_a_float_that_a_constructor_stores_raw() {
        let source = "module Lib {\n    public data Num { Num(Float) }\n    \
            public fn number(x: Float) -> Num { Num(x) }\n}\n";
        let (program, interner) = parse(source, Interner::new());
        let mut compiler = compile(&program, interner, &[]);
        let interface = interface_of(&mut compiler, &program).1;
        assert_eq!(interface.borrow_signatures["number"].params, [BorrowMode::Borrowed]);
    }

    /// The VM plans `twice` without knowing that `Lib.size` only borrows. A
    /// native importer of `Mid` reads this interface too, so it must say what
    /// a native `twice` does.
    #[test]
    fn build_module_interface_borrows_what_an_imported_function_borrows() {
        let (lib, interner) = parse(LIB, Interner::new());
        let mut compiler = compile(&lib, interner, &[]);
        let lib = interface_of(&mut compiler, &lib).1;
        assert_eq!(lib.borrow_signatures["size"].params, [BorrowMode::Borrowed]);

        let (mid, interner) = parse(MID, compiler.interner.clone());
        let mut compiler = compile(&mid, interner, &[&lib]);
        let mid = interface_of(&mut compiler, &mid).1;
        assert_eq!(mid.borrow_signatures["twice"].params, [BorrowMode::Borrowed]);
    }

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
