//! The facts about constructors that hold for a whole program, not one module.
//!
//! A module's object is cached and linked into other programs, so none of
//! these may go in it unless its cache key says so.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::PathBuf,
};

use crate::{
    core::raw_float_fields,
    diagnostics::{Diagnostic, compiler_errors::CONSTRUCTOR_TAG_CLASH, diagnostic_for},
    diagnostics::{DiagnosticBuilder, DiagnosticPhase},
    lir::tags::tag_clash,
    syntax::{
        Identifier,
        data_variant::DataVariant,
        interner::Interner,
        module_graph::{ModuleGraph, ModuleKind, ModuleNode},
        program::Program,
        statement::Statement,
    },
};

/// Calls `visit` with each constructor `program` declares and the type
/// parameters of its type.
fn each_constructor(program: &Program, visit: &mut impl FnMut(&DataVariant, &[Identifier])) {
    fn walk(statements: &[Statement], visit: &mut impl FnMut(&DataVariant, &[Identifier])) {
        for statement in statements {
            match statement {
                Statement::Data { type_params, variants, .. } => {
                    variants.iter().for_each(|variant| visit(variant, type_params));
                }
                Statement::Module { body, .. } => walk(&body.statements, visit),
                _ => {}
            }
        }
    }
    walk(&program.statements, visit);
}

/// The names of the constructors every module of `graph` declares.
pub(crate) fn constructor_names(graph: &ModuleGraph, interner: &Interner) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for node in graph.topo_order() {
        each_constructor(&node.program, &mut |variant, _| {
            names.insert(interner.resolve(variant.name).to_string());
        });
    }
    names
}

/// An error when two constructors of the program share a tag, at the
/// declaration of one the user can rename.
// @KI-145: a tag is a hash of the name, so two names can share one.
pub(crate) fn tag_clash_error(graph: &ModuleGraph, interner: &Interner) -> Option<Diagnostic> {
    let names = constructor_names(graph, interner);
    let (first, second) = tag_clash(names.iter().map(String::as_str))?;
    let mut site = None;
    for node in graph.topo_order() {
        each_constructor(&node.program, &mut |variant, _| {
            let name = interner.resolve(variant.name);
            if name == first || name == second {
                let is_users = node.kind == ModuleKind::User;
                if site.is_none() || is_users {
                    let other = if name == first { second } else { first };
                    site = Some((node.path.clone(), variant.span, name.to_string(), other));
                }
            }
        });
    }
    let (path, span, name, other) = site?;
    Some(
        diagnostic_for(&CONSTRUCTOR_TAG_CLASH)
            .with_message(format!(
                "A native build can't tell the constructors `{name}` and `{other}` apart."
            ))
            .with_file(path.to_string_lossy().to_string())
            .with_span(span)
            .with_hint_text(CONSTRUCTOR_TAG_CLASH.hint.unwrap_or_default())
            .with_phase(DiagnosticPhase::Validation),
    )
}

/// The constructors of the program that are declared more than once with
/// different raw Float fields. Every module stores the fields of these boxed.
pub(super) fn layout_clashes(
    nodes_by_path: &HashMap<PathBuf, ModuleNode>,
    interner: &Interner,
) -> HashSet<Identifier> {
    let mut declared: HashMap<Identifier, u8> = HashMap::new();
    let mut clashes = HashSet::new();
    for node in nodes_by_path.values() {
        each_constructor(&node.program, &mut |variant, type_params| {
            let raw = raw_float_fields(&variant.fields, type_params, interner);
            if *declared.entry(variant.name).or_insert(raw) != raw {
                clashes.insert(variant.name);
            }
        });
    }
    clashes
}

/// The names in `clashes` whose fields `node` would store raw in a program
/// without the clash, sorted. They belong in the key of its object.
// @KI-357: the layout they get depends on the program, not on the module.
pub(super) fn clashes_in_layout_of(
    node: &ModuleNode,
    nodes_by_path: &HashMap<PathBuf, ModuleNode>,
    clashes: &HashSet<Identifier>,
    interner: &Interner,
) -> Vec<String> {
    if clashes.is_empty() {
        return Vec::new();
    }
    let mut reached: BTreeMap<&PathBuf, &ModuleNode> = BTreeMap::new();
    let mut pending = vec![node];
    // A module of the project is compiled knowing every module of the
    // standard library in the build, imported or not.
    if node.kind != ModuleKind::FlowStdlib {
        pending.extend(nodes_by_path.values().filter(|n| n.kind == ModuleKind::FlowStdlib));
    }
    while let Some(module) = pending.pop() {
        if reached.insert(&module.path, module).is_none() {
            pending.extend(
                module.imports.iter().filter_map(|dep| nodes_by_path.get(&dep.target_path)),
            );
        }
    }
    let mut names = BTreeSet::new();
    for module in reached.values() {
        each_constructor(&module.program, &mut |variant, type_params| {
            if clashes.contains(&variant.name)
                && raw_float_fields(&variant.fields, type_params, interner) > 0
            {
                names.insert(interner.resolve(variant.name).to_string());
            }
        });
    }
    names.into_iter().collect()
}
