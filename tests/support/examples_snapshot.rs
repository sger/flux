use std::fs;
use std::path::{Path, PathBuf};

use flux::diagnostics::{Diagnostic, DiagnosticsAggregator, quality::module_skipped_note};
use flux::{
    compiler::Compiler,
    syntax::{
        lexer::Lexer, module_graph::ModuleGraph, parser::Parser, program::Program,
        statement::Statement,
    },
};

#[allow(dead_code)]
pub struct FixtureSnapshotCase {
    pub snapshot_name: String,
    pub transcript: String,
}

pub fn discover_fixtures(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let entries = fs::read_dir(dir).unwrap_or_else(|e| {
            panic!("failed to read fixture directory `{}`: {e}", dir.display())
        });

        for entry in entries {
            let entry = entry.unwrap_or_else(|e| panic!("failed to read fixture entry: {e}"));
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("flx") {
                out.push(path);
            }
        }
    }

    let mut fixtures = Vec::new();
    walk(root, &mut fixtures);
    fixtures.sort();
    fixtures
}

pub fn snapshot_name(fixtures_root: &Path, fixture: &Path) -> String {
    let rel = fixture
        .strip_prefix(fixtures_root)
        .unwrap_or_else(|_| panic!("fixture `{}` is not under root", fixture.display()));
    let mut name = rel.to_string_lossy().replace('\\', "/");
    if let Some(stripped) = name.strip_suffix(".flx") {
        name = stripped.to_string();
    }
    name.replace('/', "__")
}

#[allow(dead_code)]
pub fn run_fixture_dir_snapshots(
    workspace_root: &Path,
    fixtures_dir_rel: &str,
) -> Result<Vec<FixtureSnapshotCase>, String> {
    run_fixture_dir_snapshots_with_options(workspace_root, fixtures_dir_rel, false)
}

#[allow(dead_code)]
pub fn run_fixture_dir_snapshots_stripping_parity_metadata(
    workspace_root: &Path,
    fixtures_dir_rel: &str,
) -> Result<Vec<FixtureSnapshotCase>, String> {
    run_fixture_dir_snapshots_with_options(workspace_root, fixtures_dir_rel, true)
}

/// Like `run_fixture_dir_snapshots` but only processes fixtures that live
/// under `subdir` (a path relative to `fixtures_dir_rel`).  Snapshot names
/// are still generated relative to `fixtures_dir_rel` so existing `.snap`
/// files remain valid.
#[allow(dead_code)]
pub fn run_fixture_subdir_snapshots(
    workspace_root: &Path,
    fixtures_dir_rel: &str,
    subdir: &str,
) -> Result<Vec<FixtureSnapshotCase>, String> {
    let fixtures_root = workspace_root.join(fixtures_dir_rel);
    let subdir_path = fixtures_root.join(subdir);
    let fixtures = discover_fixtures(&fixtures_root);

    let mut cases = Vec::new();
    for fixture in fixtures {
        // Only process fixtures that live under the requested subdir.
        if !fixture.starts_with(&subdir_path) {
            continue;
        }
        let rel = fixture
            .strip_prefix(workspace_root)
            .unwrap_or(&fixture)
            .to_string_lossy()
            .replace('\\', "/");
        let snapshot = snapshot_name(&fixtures_root, &fixture);
        let transcript = build_transcript_with_options(&fixture, &rel, workspace_root, false)
            .unwrap_or_else(|e| format!("Fixture: {rel}\n== error ==\n{e}\n"));
        cases.push(FixtureSnapshotCase { snapshot_name: snapshot, transcript });
    }

    if cases.is_empty() {
        return Err(format!("no .flx fixtures found under `{}`", subdir_path.display()));
    }

    Ok(cases)
}

fn run_fixture_dir_snapshots_with_options(
    workspace_root: &Path,
    fixtures_dir_rel: &str,
    strip_parity_metadata: bool,
) -> Result<Vec<FixtureSnapshotCase>, String> {
    let fixtures_root = workspace_root.join(fixtures_dir_rel);
    let fixtures = discover_fixtures(&fixtures_root);
    if fixtures.is_empty() {
        return Err(format!("no .flx fixtures found under `{}`", fixtures_root.display()));
    }

    let mut cases = Vec::with_capacity(fixtures.len());
    for fixture in fixtures {
        let rel = fixture
            .strip_prefix(workspace_root)
            .unwrap_or(&fixture)
            .to_string_lossy()
            .replace('\\', "/");
        let snapshot = snapshot_name(&fixtures_root, &fixture);
        let transcript =
            build_transcript_with_options(&fixture, &rel, workspace_root, strip_parity_metadata)
                .unwrap_or_else(|e| format!("Fixture: {rel}\n== error ==\n{e}\n"));
        cases.push(FixtureSnapshotCase { snapshot_name: snapshot, transcript });
    }

    Ok(cases)
}

pub fn strip_parity_metadata_header(source: &str) -> &str {
    let mut offset = 0;
    let mut lines = source.split_inclusive('\n').peekable();

    while let Some(line) = lines.peek().copied() {
        let trimmed = line.trim();
        if trimmed == "// parity-expected-stdout-begin" {
            offset += line.len();
            lines.next();
            for block_line in lines.by_ref() {
                offset += block_line.len();
                if block_line.trim() == "// parity-expected-stdout-end" {
                    break;
                }
            }
            continue;
        }
        if trimmed == "// parity-expected-stderr-begin" {
            offset += line.len();
            lines.next();
            for block_line in lines.by_ref() {
                offset += block_line.len();
                if block_line.trim() == "// parity-expected-stderr-end" {
                    break;
                }
            }
            continue;
        }
        if trimmed.starts_with("// expect:") || trimmed.starts_with("// expect-error:") {
            offset += line.len();
            lines.next();
            continue;
        }
        if trimmed.is_empty() {
            offset += line.len();
            lines.next();
            continue;
        }
        break;
    }

    &source[offset..]
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next(); // consume '['
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
            continue;
        }
        out.push(ch);
    }

    out
}

pub fn normalize_transcript(text: &str, workspace_root: &Path) -> String {
    let mut normalized = strip_ansi(&text.replace("\r\n", "\n").replace('\\', "/"));

    // Strip Windows verbatim path prefixes: //?/C:/ -> C:/
    normalized = normalized.replace("//?/", "");

    let mut prefixes = vec![workspace_root.to_string_lossy().replace('\\', "/")];
    if let Ok(canonical) = workspace_root.canonicalize() {
        let canon_str = canonical.to_string_lossy().replace('\\', "/");
        // Strip //?/ from canonical prefix so it matches the already-stripped text
        prefixes.push(canon_str.replace("//?/", ""));
    }

    for prefix in prefixes {
        if prefix.is_empty() {
            continue;
        }
        let with_slash = format!("{prefix}/");
        normalized = normalized.replace(&with_slash, "");
        normalized = normalized.replace(&prefix, "");
    }

    normalized
}

fn inject_flow_prelude(program: &mut Program, parser: &mut Parser) {
    const FLOW_PRELUDE_MODULES: &[(&str, &str)] = &[
        ("Flow.Eq", "Eq.flx"),
        ("Flow.Ord", "Ord.flx"),
        ("Flow.Num", "Num.flx"),
        ("Flow.Show", "Show.flx"),
        ("Flow.Option", "Option.flx"),
        ("Flow.List", "List.flx"),
        ("Flow.String", "String.flx"),
        ("Flow.Semigroup", "Semigroup.flx"),
        ("Flow.Numeric", "Numeric.flx"),
        ("Flow.Primops", "Primops.flx"),
        ("Flow.IO", "IO.flx"),
        ("Flow.Assert", "Assert.flx"),
    ];

    let flow_dir = Path::new("lib").join("Flow");
    if !flow_dir.exists() {
        return;
    }

    let interner = parser.interner();
    let existing_imports: Vec<String> = program
        .statements
        .iter()
        .filter_map(|stmt| {
            if let Statement::Import { name, .. } = stmt {
                interner.try_resolve(*name).map(|s| s.to_string())
            } else {
                None
            }
        })
        .collect();

    let mut imports = Vec::new();
    for &(module_name, file_name) in FLOW_PRELUDE_MODULES {
        if existing_imports.iter().any(|s| s == module_name) {
            continue;
        }
        if !flow_dir.join(file_name).exists() {
            continue;
        }
        imports.push(format!("import {module_name} exposing (..)"));
    }

    if imports.is_empty() {
        return;
    }

    let prelude_source = imports.join("\n");
    let main_interner = parser.take_interner();
    let prelude_lexer = Lexer::new_with_interner(&prelude_source, main_interner);
    let mut prelude_parser = Parser::new(prelude_lexer);
    let prelude_program = prelude_parser.parse_program();

    let enriched_interner = prelude_parser.take_interner();
    parser.restore_interner(enriched_interner);

    let mut new_statements = prelude_program.statements;
    new_statements.append(&mut program.statements);
    program.statements = new_statements;
}

/// The values of the `// <name>:` lines in the fixture's leading comment
/// block, the same header parity-check reads.
fn header_directives<'a>(source: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    source
        .lines()
        .map(str::trim)
        .take_while(|line| line.is_empty() || line.starts_with("//"))
        .filter_map(move |line| {
            line.strip_prefix("//")?.trim().strip_prefix(name)?.strip_prefix(':').map(str::trim)
        })
}

fn collect_roots(
    fixture: &Path,
    workspace_root: &Path,
    fixture_rel: &str,
    header_roots: &[&str],
) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> =
        header_roots.iter().map(|root| workspace_root.join(root)).collect();
    if fixture_rel.starts_with("tests/programs/runtime_boundaries/RuntimeBoundaries/") {
        roots.push(workspace_root.join("tests/programs/runtime_boundaries"));
    }
    if let Some(parent) = fixture.parent() {
        roots.push(parent.to_path_buf());
    }
    let src_root = workspace_root.join("src");
    if src_root.exists() {
        roots.push(src_root);
    }
    let lib_root = workspace_root.join("lib");
    if lib_root.exists() {
        roots.push(lib_root);
    }
    roots
}

#[allow(dead_code)]
pub fn build_transcript(
    fixture: &Path,
    fixture_rel: &str,
    workspace_root: &Path,
) -> Result<String, String> {
    build_transcript_with_options(fixture, fixture_rel, workspace_root, false)
}

pub fn build_transcript_with_options(
    fixture: &Path,
    fixture_rel: &str,
    workspace_root: &Path,
    strip_parity_metadata: bool,
) -> Result<String, String> {
    let source = fs::read_to_string(fixture)
        .map_err(|e| format!("failed to read `{}`: {e}", fixture.display()))?;
    let header_roots: Vec<&str> = header_directives(&source, "root").collect();
    let strict = header_directives(&source, "flags")
        .flat_map(str::split_whitespace)
        .any(|flag| flag == "--strict");
    let source =
        if strip_parity_metadata { strip_parity_metadata_header(&source) } else { source.as_str() };

    let lexer = Lexer::new(source);
    let mut parser = Parser::new(lexer);
    let mut program = parser.parse_program();

    let mut diagnostics: Vec<Diagnostic> = std::mem::take(&mut parser.errors);
    let entry_failed = !diagnostics.is_empty();
    let mut compile_status = String::from("ok");

    // As the driver does (proposal 0203): the graph is built even when the
    // entry failed to parse, only a graph that couldn't be built stops before
    // type checking, and a module that failed is skipped with the modules
    // importing it while every other module is still compiled.
    {
        inject_flow_prelude(&mut program, &mut parser);
        let roots = collect_roots(fixture, workspace_root, fixture_rel, &header_roots);

        let interner = parser.take_interner();

        let graph_result =
            ModuleGraph::build_with_entry_and_roots(fixture, &program, interner, &roots);
        let graph_had_diagnostics = !graph_result.diagnostics.is_empty();
        diagnostics.extend(graph_result.diagnostics);
        if graph_result.graph_failed {
            compile_status = String::from("failed (module)");
        } else {
            let mut compiler = Compiler::new_with_interner(fixture_rel, graph_result.interner);
            // The graph keys modules by canonical path.
            let entry_path = fs::canonicalize(fixture).unwrap_or_else(|_| fixture.to_path_buf());
            let mut failed = graph_result.failed_modules;
            if entry_failed {
                failed.insert(entry_path.clone());
            }
            let mut ordered_nodes = graph_result.graph.topo_order();
            ordered_nodes.sort_by_key(|node| {
                if node.kind == flux::syntax::module_graph::ModuleKind::FlowStdlib { 0 } else { 1 }
            });
            let nodes_by_path: std::collections::HashMap<_, _> =
                ordered_nodes.iter().map(|node| (node.path.clone(), node)).collect();
            for node in &ordered_nodes {
                if entry_failed && node.path == entry_path {
                    continue;
                }
                if let Some(dep) = node.imports.iter().find(|dep| failed.contains(&dep.target_path))
                {
                    failed.insert(node.path.clone());
                    let display = node.path.to_string_lossy().to_string();
                    diagnostics.push(module_skipped_note(
                        display.clone(),
                        display,
                        dep.name.clone(),
                    ));
                    continue;
                }
                // Mirror the driver (`src/driver/run_program/modules.rs`): one
                // shared compiler, but each module's dependencies preloaded
                // before it compiles, and every stdlib module preloaded for a
                // module that is not itself stdlib.
                for dep in &node.imports {
                    if let Some(dep_node) = nodes_by_path.get(&dep.target_path) {
                        compiler.preload_dependency_program(&dep_node.program);
                    }
                }
                if node.kind != flux::syntax::module_graph::ModuleKind::FlowStdlib {
                    for (path, dep_node) in &nodes_by_path {
                        if !node.imports.iter().any(|dep| &dep.target_path == path)
                            && dep_node.kind == flux::syntax::module_graph::ModuleKind::FlowStdlib
                        {
                            compiler.preload_dependency_program(&dep_node.program);
                        }
                    }
                }
                // As the driver does: the stdlib is never compiled strictly
                // on behalf of a user program, and only the entry needs `main`.
                compiler.set_strict_mode(
                    strict && node.kind != flux::syntax::module_graph::ModuleKind::FlowStdlib,
                );
                compiler.set_strict_require_main(node.path == entry_path);
                compiler.set_file_path(node.path.to_string_lossy().to_string());
                compiler.set_current_module_kind(node.kind);
                if let Err(mut diags) = compiler.compile(&node.program) {
                    for diag in &mut diags {
                        if diag.file().is_none() {
                            diag.set_file(node.path.to_string_lossy().to_string());
                        }
                    }
                    diagnostics.append(&mut diags);
                    failed.insert(node.path.clone());
                }
            }
            if entry_failed {
                compile_status = String::from("failed (parse)");
            } else if graph_had_diagnostics {
                compile_status = String::from("failed (module)");
            } else if !diagnostics.is_empty() {
                compile_status = String::from("failed (compile)");
            }
        }
    }
    if entry_failed && compile_status == "failed (module)" {
        compile_status = String::from("failed (parse)");
    }

    let diagnostics_text = if diagnostics.is_empty() {
        String::from("<none>")
    } else {
        DiagnosticsAggregator::new(&diagnostics)
            .with_default_source(fixture_rel, source)
            .with_file_headers(false)
            .report()
            .rendered
    };

    let normalized_diagnostics = normalize_transcript(&diagnostics_text, workspace_root);

    Ok(format!(
        "Fixture: {fixture_rel}\n== compile ==\n{compile_status}\n== diagnostics ==\n{}\n== stdout ==\n<not executed>\n",
        normalized_diagnostics.trim_end()
    ))
}
