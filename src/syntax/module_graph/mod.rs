use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use crate::{
    diagnostics::{Diagnostic, position::Position},
    syntax::{
        interner::Interner, lexer::Lexer,
        module_graph::module_resolution::parse_program_with_interner, parser::Parser,
        program::Program, statement::Statement,
    },
};

mod module_binding;
mod module_order;
mod module_resolution;

pub use module_binding::{
    import_binding_name, is_valid_module_alias, is_valid_module_name, module_binding_name,
};

use module_order::topo_order;
pub use module_resolution::ModuleRoot;
#[cfg(test)]
pub(crate) use module_resolution::count_parsed_modules;
use module_resolution::{
    namespace_escape, normalize_roots, resolve_import_path, resolve_imports, validate_file_kind,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModuleId(String);

impl ModuleId {
    fn from_path(path: &Path) -> (Self, PathBuf) {
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let id = ModuleId(canonical.to_string_lossy().to_string());
        (id, canonical)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ModuleKind {
    #[default]
    User,
    FlowStdlib,
}

impl ModuleKind {
    pub fn of_module_named(name: &str) -> Self {
        if name.starts_with("Flow.") { Self::FlowStdlib } else { Self::User }
    }

    pub fn of_program(program: &Program, interner: &Interner) -> Self {
        let module_name = program.statements.iter().find_map(|statement| match statement {
            Statement::Module { name, .. } => Some(*name),
            _ => None,
        });
        module_name
            .and_then(|name| interner.try_resolve(name))
            .map_or(Self::User, Self::of_module_named)
    }
}

/// `program` with the `prelude`'s import lines it doesn't import itself put
/// before its own statements.
fn with_prelude(
    mut program: Program,
    interner: Interner,
    prelude: &[(String, String)],
) -> (Program, Interner) {
    let imported: Vec<String> = program
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Statement::Import { name, .. } => interner.try_resolve(*name).map(str::to_string),
            _ => None,
        })
        .collect();
    let lines: Vec<&str> = prelude
        .iter()
        .filter(|(module, _)| !imported.contains(module))
        .map(|(_, line)| line.as_str())
        .collect();
    if lines.is_empty() {
        return (program, interner);
    }
    let mut parser = Parser::new(Lexer::new_with_interner(lines.join("\n"), interner));
    let mut statements = parser.parse_program().statements;
    let interner = parser.take_interner();
    statements.append(&mut program.statements);
    program.statements = statements;
    (program, interner)
}

#[derive(Debug, Clone)]
pub struct ImportEdge {
    pub name: String,
    pub position: Position,
    pub target: ModuleId,
    pub target_path: PathBuf,
}

/// A module of the program. `P` is `()` in a graph built from what the cache
/// remembers, so code that needs the parsed program can't be handed one.
#[derive(Debug, Clone)]
pub struct ModuleNode<P = Program> {
    pub id: ModuleId,
    pub path: PathBuf,
    pub kind: ModuleKind,
    pub program: P,
    pub imports: Vec<ImportEdge>,
}

impl<P> ModuleNode<P> {
    pub fn import_names(&self) -> Vec<String> {
        self.imports.iter().map(|edge| edge.name.clone()).collect()
    }
}

#[derive(Debug, Clone)]
pub struct ModuleGraph<P = Program> {
    entry: ModuleId,
    nodes: HashMap<ModuleId, ModuleNode<P>>,
    order: Vec<ModuleId>,
}

/// Result of building a module graph. Always returns whatever graph could be
/// constructed (possibly empty) alongside any diagnostics collected during
/// module discovery, parsing, validation, and topological sorting.
pub struct GraphBuildResult {
    pub graph: ModuleGraph,
    pub interner: Interner,
    pub diagnostics: Vec<Diagnostic>,
    /// Canonical paths of modules that failed to parse or validate.
    pub failed_modules: HashSet<PathBuf>,
    /// An import resolved to no module, or the imports form a cycle, so the
    /// graph is missing modules or edges. Unlike a module in
    /// `failed_modules`, which is skipped with the modules importing it, a
    /// failed graph stops the compile before any module is type-checked
    /// (proposal 0203).
    pub graph_failed: bool,
}

impl ModuleGraph {
    /// Build a graph from unscoped roots: every root satisfies every import.
    /// This is script mode and the `--root` escape hatch.
    pub fn build_with_entry_and_roots(
        entry_path: &Path,
        entry_program: &Program,
        interner: Interner,
        roots: &[PathBuf],
    ) -> GraphBuildResult {
        let roots: Vec<ModuleRoot> = roots.iter().cloned().map(ModuleRoot::unscoped).collect();
        Self::build_with_entry_and_module_roots(entry_path, entry_program, interner, &roots)
    }

    /// Build a graph from roots that may be scoped to package namespaces
    /// (proposal 0177 Phase 1). A scoped root only satisfies imports beneath
    /// its namespace, so two packages can each ship a `Json` module.
    pub fn build_with_entry_and_module_roots(
        entry_path: &Path,
        entry_program: &Program,
        interner: Interner,
        roots: &[ModuleRoot],
    ) -> GraphBuildResult {
        Self::build_with_prelude(entry_path, entry_program, interner, roots, &[])
    }

    /// Build a graph in which each user module file gets the `prelude`'s
    /// imports it doesn't make itself, as the driver gives them to the entry
    /// file: `(module name, import line)` pairs. Without them a module's call
    /// of `map` resolves on the VM only when the prelude happened to be
    /// compiled first, and natively never (KI-187).
    pub fn build_with_prelude(
        entry_path: &Path,
        entry_program: &Program,
        interner: Interner,
        roots: &[ModuleRoot],
        prelude: &[(String, String)],
    ) -> GraphBuildResult {
        let mut diagnostics = Vec::new();
        let mut failed_modules: HashSet<PathBuf> = HashSet::new();
        let mut graph_failed = false;
        let (entry_id, entry_path) = ModuleId::from_path(entry_path);
        let roots = normalize_roots(roots);

        let mut nodes: HashMap<ModuleId, ModuleNode> = HashMap::new();
        let mut pending: Vec<PathBuf> = vec![entry_path.clone()];
        let mut interner = interner;

        while let Some(path) = pending.pop() {
            let (id, canonical_path) = ModuleId::from_path(&path);
            if nodes.contains_key(&id) || failed_modules.contains(&canonical_path) {
                continue;
            }

            let program = if id == entry_id {
                entry_program.clone()
            } else {
                let (program, mut parse_diagnostics, returned_interner) =
                    parse_program_with_interner(&canonical_path, interner);

                interner = returned_interner;
                diagnostics.append(&mut parse_diagnostics);

                match program {
                    Some(program)
                        if ModuleKind::of_program(&program, &interner) == ModuleKind::User =>
                    {
                        let (program, returned_interner) = with_prelude(program, interner, prelude);
                        interner = returned_interner;
                        program
                    }
                    Some(program) => program,
                    None => {
                        failed_modules.insert(canonical_path);
                        continue;
                    }
                }
            };

            if let Err(mut diags) =
                validate_file_kind(&canonical_path, &program, id == entry_id, &roots, &interner)
            {
                diagnostics.append(&mut diags);
                failed_modules.insert(canonical_path);
                continue;
            }

            let imports = match resolve_imports(&canonical_path, &program, &roots, &interner) {
                Ok(mut imports) => {
                    // Sort edges by stable ID to make traversal deterministic.
                    imports.sort_by(|a, b| a.target.as_str().cmp(b.target.as_str()));
                    imports
                }
                Err(mut diags) => {
                    diagnostics.append(&mut diags);
                    graph_failed = true;
                    Vec::new()
                }
            };

            for edge in &imports {
                pending.push(edge.target_path.clone());
            }

            nodes.insert(
                id.clone(),
                ModuleNode {
                    id,
                    path: canonical_path,
                    kind: ModuleKind::of_program(&program, &interner),
                    program,
                    imports,
                },
            );
        }

        // Topological sort on successfully parsed modules only.
        // On cycle, push the diagnostic and use an empty order (nothing compiles).
        let order = match topo_order(&nodes, &entry_id) {
            Ok(order) => order,
            Err(diag) => {
                diagnostics.push(*diag);
                graph_failed = true;
                Vec::new()
            }
        };

        GraphBuildResult {
            graph: Self { entry: entry_id, nodes, order },
            interner,
            diagnostics,
            failed_modules,
            graph_failed,
        }
    }
}

/// What the cache remembers of a module.
pub struct ModuleOutline {
    pub name: String,
    pub imports: Vec<String>,
}

impl ModuleGraph<()> {
    /// The graph `build_with_prelude` would build, from what `outline_of`
    /// remembers of each imported module.
    ///
    /// The imports are looked up on disk again, because a file that has
    /// appeared or gone can change which module a name means. `None` when any
    /// module isn't remembered or anything is wrong with the graph: only the
    /// full build has the positions to report it.
    pub fn from_outlines(
        entry_path: &Path,
        entry_program: &Program,
        interner: &Interner,
        roots: &[ModuleRoot],
        prelude: &[(String, String)],
        mut outline_of: impl FnMut(&Path) -> Option<ModuleOutline>,
    ) -> Option<Self> {
        let (entry_id, entry_path) = ModuleId::from_path(entry_path);
        let roots = normalize_roots(roots);
        validate_file_kind(&entry_path, entry_program, true, &roots, interner).ok()?;
        let mut entry_imports =
            resolve_imports(&entry_path, entry_program, &roots, interner).ok()?;
        entry_imports.sort_by(|a, b| a.target.as_str().cmp(b.target.as_str()));

        let mut resolved: HashMap<String, (ModuleId, PathBuf)> = HashMap::new();
        let mut pending: Vec<ImportEdge> = entry_imports.clone();
        let mut nodes = HashMap::from([(
            entry_id.clone(),
            ModuleNode {
                id: entry_id.clone(),
                path: entry_path,
                kind: ModuleKind::of_program(entry_program, interner),
                program: (),
                imports: entry_imports,
            },
        )]);
        let mut names: HashMap<ModuleId, String> = HashMap::new();

        while let Some(edge) = pending.pop() {
            if edge.target == entry_id {
                return None;
            }
            if let Some(name) = names.get(&edge.target) {
                if *name != edge.name {
                    return None;
                }
                continue;
            }
            let outline = outline_of(&edge.target_path)?;
            if outline.name != edge.name
                || namespace_escape(&outline.name, &edge.target_path, &roots).is_some()
            {
                return None;
            }
            let kind = ModuleKind::of_module_named(&outline.name);
            // A prelude module the compiler has gained since is imported by
            // every user module, though this one doesn't remember it.
            if kind == ModuleKind::User
                && !prelude.iter().all(|(module, _)| outline.imports.contains(module))
            {
                return None;
            }

            let mut imports = Vec::with_capacity(outline.imports.len());
            for name in outline.imports {
                let (target, target_path) = match resolved.get(&name) {
                    Some(found) => found.clone(),
                    None => {
                        let position = Position::default();
                        let found =
                            resolve_import_path(&edge.target_path, &name, position, &roots).ok()?;
                        resolved.insert(name.clone(), found.clone());
                        found
                    }
                };
                imports.push(ImportEdge {
                    name,
                    position: Position::default(),
                    target,
                    target_path,
                });
            }
            imports.sort_by(|a, b| a.target.as_str().cmp(b.target.as_str()));
            pending.extend(imports.iter().cloned());
            names.insert(edge.target.clone(), outline.name);
            nodes.insert(
                edge.target.clone(),
                ModuleNode { id: edge.target, path: edge.target_path, kind, program: (), imports },
            );
        }

        let order = topo_order(&nodes, &entry_id).ok()?;
        Some(Self { entry: entry_id, nodes, order })
    }
}

impl<P> ModuleGraph<P> {
    pub fn topo_order(&self) -> Vec<&ModuleNode<P>> {
        self.order.iter().filter_map(|id| self.nodes.get(id)).collect()
    }

    pub fn entry_node(&self) -> Option<&ModuleNode<P>> {
        self.nodes.get(&self.entry)
    }

    pub fn topo_levels(&self) -> Vec<Vec<&ModuleNode<P>>> {
        let mut levels: HashMap<&ModuleId, usize> = HashMap::new();
        for module_id in &self.order {
            let node =
                self.nodes.get(module_id).expect("topo order should reference known modules");
            let level = node
                .imports
                .iter()
                .filter_map(|edge| levels.get(&edge.target))
                .max()
                .map_or(0, |dep_level| dep_level + 1);
            levels.insert(module_id, level);
        }

        let max_level = levels.values().copied().max().unwrap_or(0);
        let mut grouped: Vec<Vec<&ModuleNode<P>>> = vec![Vec::new(); max_level + 1];
        for module_id in &self.order {
            let level = *levels.get(module_id).expect("topo level should exist for ordered module");
            grouped[level].push(
                self.nodes.get(module_id).expect("topo order should reference known modules"),
            );
        }
        for level in &mut grouped {
            level.sort_by(|left, right| left.path.cmp(&right.path));
        }
        grouped
    }

    pub fn imported_files(&self) -> Vec<String> {
        let mut files: Vec<String> = self
            .nodes
            .keys()
            .filter(|id| **id != self.entry)
            .map(|id| id.as_str().to_string())
            .collect();
        files.sort();
        files
    }

    /// Returns the number of modules in the graph (including the entry).
    pub fn module_count(&self) -> usize {
        self.nodes.len()
    }
}

#[cfg(test)]
mod module_graph_test;
