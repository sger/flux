use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use crate as flux;
use crate::driver::frontend::{
    collect_module_roots, collect_roots, flow_prelude_imports, inject_flow_prelude,
    validate_no_primops_import,
};
use crate::driver::shared::tag_and_attach_file;
use flux::{
    diagnostics::Diagnostic,
    shared::{cache_paths::CacheLayout, pass_times},
    syntax::{
        interner::Interner,
        lexer::Lexer,
        module_graph::{GraphBuildResult, ModuleGraph, ModuleRoot},
        parser::Parser,
        program::Program,
    },
};

pub(crate) struct ProgramContext {
    pub(crate) source: String,
    pub(crate) program: Program,
    pub(crate) graph_result: GraphBuildResult,
    pub(crate) entry_has_errors: bool,
    pub(crate) parse_ms: f64,
    pub(crate) all_diagnostics: Vec<Diagnostic>,
    pub(crate) entry_path: PathBuf,
    pub(crate) cache_layout: CacheLayout,
}

/// The entry file, parsed, with everything its module graph is built from.
pub(crate) struct ParsedEntry {
    pub(crate) source: String,
    pub(crate) program: Program,
    pub(crate) interner: Interner,
    pub(crate) roots: Vec<ModuleRoot>,
    /// The prelude's import lines, for the user modules it imports.
    pub(crate) prelude: Vec<(String, String)>,
    pub(crate) entry_has_errors: bool,
    pub(crate) manifest_failed: bool,
    pub(crate) parse_start: Instant,
    pub(crate) all_diagnostics: Vec<Diagnostic>,
    pub(crate) entry_path: PathBuf,
    pub(crate) cache_layout: CacheLayout,
}

/// A manifest that exists but does not resolve is a hard error: the user asked
/// for a package build and cannot get one.
fn manifest_diagnostic(message: &str, path: &str) -> flux::diagnostics::Diagnostic {
    use flux::diagnostics::position::{Position, Span};
    flux::diagnostics::Diagnostic::make_error(
        &flux::diagnostics::MANIFEST_UNRESOLVED,
        &[message],
        path.to_string(),
        Span::new(Position::default(), Position::default()),
    )
}

/// Parses `source` as the entry file at `path`, which need not exist on disk:
/// `flux eval` compiles a synthetic in-memory program rooted at the current
/// directory. The path still chooses the cache layout and the module roots, and
/// names the file in diagnostics.
pub(crate) fn parse_entry(
    path: &str,
    source: String,
    extra_roots: &[PathBuf],
    roots_only: bool,
    cache_layout: CacheLayout,
    trace_aether: bool,
    use_native_backend: bool,
) -> ParsedEntry {
    let entry_path = Path::new(path).to_path_buf();

    let parse_start = Instant::now();
    let lexer = Lexer::new(&source);
    let mut parser = Parser::new(lexer);
    let program = pass_times::time("parse", || parser.parse_program());

    let mut all_diagnostics: Vec<Diagnostic> = Vec::new();
    let mut parse_warnings = parser.take_warnings();
    tag_and_attach_file(&mut parse_warnings, flux::diagnostics::DiagnosticPhase::Parse, path);
    all_diagnostics.append(&mut parse_warnings);

    let parse_failed = !parser.errors.is_empty();
    if parse_failed {
        tag_and_attach_file(&mut parser.errors, flux::diagnostics::DiagnosticPhase::Parse, path);
        all_diagnostics.append(&mut parser.errors);
    }

    let mut program = program;
    let mut primops_import_diags = validate_no_primops_import(&program, parser.interner(), path);
    // Any error in the entry before type checking makes it a failed module,
    // which `compile_modules` skips (proposal 0203). The run used to stop on
    // every error before compiling, so an E083 alone never needed this.
    let entry_has_errors = parse_failed || !primops_import_diags.is_empty();
    if !primops_import_diags.is_empty() {
        tag_and_attach_file(
            &mut primops_import_diags,
            flux::diagnostics::DiagnosticPhase::Parse,
            path,
        );
        all_diagnostics.append(&mut primops_import_diags);
    }
    let prelude = if trace_aether { Vec::new() } else { flow_prelude_imports(Path::new(path)) };
    if !trace_aether {
        inject_flow_prelude(&mut program, &mut parser, use_native_backend, Path::new(path));
    }

    let interner = parser.take_interner();
    let mut manifest_failed = false;
    // Package roots come from the Flux manifest resolver when the entry file
    // belongs to a project; otherwise these are the unscoped script-mode roots.
    let finding_roots = pass_times::start("module roots");
    let roots =
        match collect_module_roots(&entry_path, extra_roots, roots_only, cache_layout.root()) {
            Ok(roots) => roots,
            Err(message) => {
                manifest_failed = true;
                // Keep the unscoped roots so the stdlib still resolves: without
                // them the manifest error is buried under a cascade of missing
                // `Flow.*` imports.
                all_diagnostics.push(manifest_diagnostic(&message, path));
                collect_roots(&entry_path, extra_roots, roots_only)
                    .into_iter()
                    .map(ModuleRoot::unscoped)
                    .collect()
            }
        };
    drop(finding_roots);

    ParsedEntry {
        source,
        program,
        interner,
        roots,
        prelude,
        entry_has_errors,
        manifest_failed,
        parse_start,
        all_diagnostics,
        entry_path,
        cache_layout,
    }
}

impl ParsedEntry {
    /// Parses every module the entry reaches.
    pub(crate) fn build_graph(self) -> ProgramContext {
        let mut all_diagnostics = self.all_diagnostics;
        let mut graph_result = pass_times::time("module graph", || {
            ModuleGraph::build_with_prelude(
                &self.entry_path,
                &self.program,
                self.interner,
                &self.roots,
                &self.prelude,
            )
        });
        // A manifest that doesn't resolve leaves the roots unknown, so the graph
        // can't be trusted either (proposal 0203).
        graph_result.graph_failed |= self.manifest_failed;
        let parse_ms = self.parse_start.elapsed().as_secs_f64() * 1000.0;
        let mut graph_diags = std::mem::take(&mut graph_result.diagnostics);
        tag_and_attach_file(
            &mut graph_diags,
            flux::diagnostics::DiagnosticPhase::ModuleGraph,
            &self.entry_path.to_string_lossy(),
        );
        all_diagnostics.extend(graph_diags);

        ProgramContext {
            source: self.source,
            program: self.program,
            graph_result,
            entry_has_errors: self.entry_has_errors,
            parse_ms,
            all_diagnostics,
            entry_path: self.entry_path,
            cache_layout: self.cache_layout,
        }
    }
}
