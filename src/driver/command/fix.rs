//! `flux fix`: makes the edits the compiler and the linter suggest.
//!
//! An edit is kept only if the file still says what it said before, so each
//! kind has its own test. All of them work on the text in memory, and the file
//! is written once at the end.

use std::collections::HashSet;
use std::path::Path;

use crate::{
    diagnostics::{
        Applicability, Diagnostic, Severity,
        edits::{TextEdit, apply_edits, position_offset},
        position::Position,
    },
    driver::{
        backend::Backend,
        command::shared::{read_command_source, require_input_path},
        flags::DriverFlags,
        frontend::is_prelude_module,
        mode::RunGoal,
        pipeline::program::{CheckedSource, RunProgramRequest, check_source},
        progress,
        session::DriverSession,
        support::shared::{DiagnosticRenderRequest, emit_diagnostics},
    },
    syntax::{
        interner::Interner,
        lexer::Lexer,
        linter::Linter,
        module_graph::{ModuleGraph, ModuleKind, ModuleNode},
        parser::Parser,
        program::Program,
        statement::{ImportExposing, Statement},
        token::Token,
        token_type::TokenType,
    },
};

/// What `flux fix` was asked to do.
#[derive(Debug, Clone, Copy, Default)]
pub struct FixOptions {
    /// Report the fixes and write nothing.
    pub check: bool,
    /// Make the edits that may be wrong too.
    pub all: bool,
}

/// One edit, with the line it is on and what to tell the user.
#[derive(Debug, Clone)]
struct Fix {
    edit: TextEdit,
    line: usize,
    description: String,
}

/// An unused import. Its line is deleted in the end, but its test blanks it out
/// instead, so that every other line keeps its number.
#[derive(Debug, Clone)]
struct ImportFix {
    deletion: Fix,
    blank: TextEdit,
}

/// Fixes the file in `flags`. Returns whether the file is now free of errors
/// and, for `--check`, had nothing to fix.
pub fn run(mut flags: DriverFlags, options: FixOptions) -> bool {
    progress::silence();
    flags.backend.selected = Backend::Vm;
    flags.runtime.goal = RunGoal::Check;
    flags.runtime.quiet = true;
    flags.cache.no_cache = true;
    let path = require_input_path(&flags, crate::cli::render::text::fix_usage());
    let original = read_command_source(path);
    let session = DriverSession::from(&flags);
    let mut fixer = Fixer {
        request: RunProgramRequest { path, flags: &flags, session: &session },
        options,
        source: original.clone(),
        fixes: Vec::new(),
    };
    match fixer.fix_all() {
        Ok(checked) => fixer.finish(&original, &checked),
        Err(message) => {
            progress::error(&message);
            false
        }
    }
}

struct Fixer<'a> {
    request: RunProgramRequest<'a>,
    options: FixOptions,
    source: String,
    fixes: Vec<Fix>,
}

impl Fixer<'_> {
    /// Makes every fix, and returns what the compiler says about the result.
    fn fix_all(&mut self) -> Result<CheckedSource, String> {
        self.fix_syntax();
        if !parse_errors(&self.source).is_empty() {
            return self.check(&self.source);
        }
        let checked = self.fix_compile_errors()?;
        if checked.errors().next().is_some() {
            return Ok(checked);
        }
        self.fix_lints(checked)
    }

    fn check(&self, source: &str) -> Result<CheckedSource, String> {
        check_source(self.request, source.to_string())
    }

    /// Replaces the tokens the parser says are wrong. It stops reading at some
    /// errors, so fixing one can show the next.
    fn fix_syntax(&mut self) {
        loop {
            let errors = parse_errors(&self.source);
            let fixes = self.suggested(&errors);
            let kept = largest_passing(fixes, |fixes| {
                let after = parse_errors(&self.with(fixes));
                parses_better(&errors, fixes, &after, |error| {
                    error.suggestions().iter().any(|edit| self.wants(edit.applicability))
                })
            });
            if !self.make(kept) {
                return;
            }
        }
    }

    /// Makes the suggestions of the type checker and the passes after it that
    /// leave fewer errors and no new one.
    fn fix_compile_errors(&mut self) -> Result<CheckedSource, String> {
        loop {
            let checked = self.check(&self.source)?;
            let errors: Vec<Diagnostic> = checked.errors().cloned().collect();
            let kept = largest_passing(self.suggested(&errors), |fixes| {
                self.check(&self.with(fixes)).is_ok_and(|after| {
                    let left: Vec<&Diagnostic> = after.errors().collect();
                    left.len() < errors.len()
                        && left
                            .iter()
                            .all(|error| errors.iter().any(|old| says_the_same(old, error)))
                })
            });
            if !self.make(kept) {
                return Ok(checked);
            }
        }
    }

    /// Removes unused imports and marks unused `let`s, in a file without errors.
    fn fix_lints(&mut self, checked: CheckedSource) -> Result<CheckedSource, String> {
        let kept = largest_passing(unused_lets(&self.source), |fixes| {
            self.check(&self.with(fixes)).is_ok_and(|after| after.errors().next().is_none())
        });
        let checked = if self.make(kept) { self.check(&self.source)? } else { checked };

        // Without the same Core, some name found another definition.
        let Some(core) = &checked.core else { return Ok(checked) };
        let candidates = unused_imports(&self.source, &checked.graph);
        let kept = largest_passing(candidates, |imports| {
            let blanks: Vec<TextEdit> = imports.iter().map(|import| import.blank.clone()).collect();
            self.check(&apply_edits(&self.source, &blanks))
                .is_ok_and(|after| after.core.as_ref() == Some(core))
        });
        if self.make(kept.into_iter().map(|import| import.deletion).collect()) {
            return self.check(&self.source);
        }
        Ok(checked)
    }

    /// The edits this file's errors suggest, without the guesses unless they
    /// were asked for.
    fn suggested(&self, errors: &[Diagnostic]) -> Vec<Fix> {
        self.suggestions(errors)
            .filter(|(_, applicability)| self.wants(*applicability))
            .map(|(fix, _)| fix)
            .collect()
    }

    fn wants(&self, applicability: Applicability) -> bool {
        self.options.all || applicability == Applicability::Safe
    }

    fn suggestions(&self, errors: &[Diagnostic]) -> impl Iterator<Item = (Fix, Applicability)> {
        let mut seen = HashSet::new();
        errors
            .iter()
            .filter(|error| error.file().is_none_or(|file| same_file(file, self.request.path)))
            .flat_map(Diagnostic::suggestions)
            .filter_map(|suggestion| {
                let edit = TextEdit::from_suggestion(&self.source, suggestion)?;
                let old = &self.source[edit.start..edit.end];
                let new = &edit.replacement;
                if old == new || !seen.insert((edit.start, edit.end)) {
                    return None;
                }
                let description = format!("replace `{old}` with `{new}`");
                let line = suggestion.span.start.line;
                Some((Fix { edit, line, description }, suggestion.applicability))
            })
            .collect::<Vec<_>>()
            .into_iter()
    }

    fn with(&self, fixes: &[Fix]) -> String {
        let edits: Vec<TextEdit> = fixes.iter().map(|fix| fix.edit.clone()).collect();
        apply_edits(&self.source, &edits)
    }

    /// Makes `fixes`, and returns whether there were any.
    fn make(&mut self, fixes: Vec<Fix>) -> bool {
        if fixes.is_empty() {
            return false;
        }
        self.source = self.with(&fixes);
        self.fixes.extend(fixes);
        true
    }

    /// Writes the file, and says what was done and what is left.
    fn finish(mut self, original: &str, checked: &CheckedSource) -> bool {
        let path = self.request.path;
        let changed = self.source != original;
        if changed
            && !self.options.check
            && let Err(err) = std::fs::write(path, &self.source)
        {
            progress::error(&format!("Error writing {path}: {err}"));
            return false;
        }

        // Only the last step changes how many lines there are, so every line
        // number is the one the file had.
        self.fixes.sort_by_key(|fix| (fix.line, fix.edit.start));
        let count = match self.fixes.len() {
            1 => "1 fix".to_string(),
            count => format!("{count} fixes"),
        };
        match (changed, self.options.check) {
            (false, _) => println!("Nothing to fix in {path}"),
            (true, false) => println!("Made {count} in {path}:"),
            (true, true) => println!("{count} to make in {path}:"),
        }
        for fix in &self.fixes {
            println!("  line {}: {}", fix.line, fix.description);
        }

        let errors: Vec<Diagnostic> = checked.errors().cloned().collect();
        if !errors.is_empty() {
            self.print_errors_left(&errors);
        }
        errors.is_empty() && !(changed && self.options.check)
    }

    fn print_errors_left(&self, errors: &[Diagnostic]) {
        let flags = &self.request.flags.diagnostics;
        emit_diagnostics(DiagnosticRenderRequest {
            diagnostics: errors,
            default_file: Some(self.request.path),
            default_source: Some(&self.source),
            show_file_headers: false,
            max_errors: flags.max_errors,
            format: flags.diagnostics_format,
            all_errors: flags.all_errors,
            text_to_stderr: true,
        });
        let has_guesses = self
            .suggestions(errors)
            .any(|(_, applicability)| applicability == Applicability::Guess);
        if has_guesses && !self.options.all {
            println!("Some suggestions may be wrong. To try them too, run `flux fix --all`.");
        }
    }
}

/// `items` when they pass together. Otherwise the ones that pass when added one
/// at a time.
fn largest_passing<T: Clone>(items: Vec<T>, mut passes: impl FnMut(&[T]) -> bool) -> Vec<T> {
    if items.is_empty() || passes(&items) {
        return items;
    }
    if items.len() == 1 {
        return Vec::new();
    }
    let mut kept = Vec::new();
    for item in items {
        kept.push(item);
        if !passes(&kept) {
            kept.pop();
        }
    }
    kept
}

fn parse(source: &str) -> (Program, Parser) {
    let mut parser = Parser::new(Lexer::new(source));
    let program = parser.parse_program();
    (program, parser)
}

fn parse_errors(source: &str) -> Vec<Diagnostic> {
    parse(source).1.errors
}

/// Whether `fixes` lead from the parse errors `before` to `after` without
/// breaking anything.
///
/// An error further down may only have been hidden, so it is allowed. One on a
/// fixed line isn't, even if it was there before: `0 -> a | b, 1 -> c` reads
/// `|` as the end of the arm, and with a `,` there the line still makes no
/// sense. It is allowed when `fixable` though, as with the `elsif` after an
/// `elif`.
fn parses_better(
    before: &[Diagnostic],
    fixes: &[Fix],
    after: &[Diagnostic],
    fixable: impl Fn(&Diagnostic) -> bool,
) -> bool {
    let first = fixes.iter().map(|fix| fix.line).min().unwrap_or(0);
    after.iter().all(|error| {
        let line = error.span().map_or(0, |span| span.start.line);
        if line < first {
            before.iter().any(|old| old.span() == error.span() && says_the_same(old, error))
        } else {
            fixable(error) || fixes.iter().all(|fix| fix.line != line)
        }
    })
}

fn says_the_same(a: &Diagnostic, b: &Diagnostic) -> bool {
    a.severity() == Severity::Error && a.code() == b.code() && a.message() == b.message()
}

fn same_file(a: &str, b: &str) -> bool {
    let (a, b) = (Path::new(a), Path::new(b));
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Where the linter reports `code`.
fn lint_positions(program: &Program, interner: &Interner, code: &str) -> HashSet<Position> {
    Linter::new(None, interner)
        .lint(program)
        .iter()
        .filter(|warning| warning.code() == Some(code))
        .filter_map(Diagnostic::position)
        .collect()
}

/// The unused `let`s inside functions, each to be renamed from `x` to `_x`.
///
/// The linter doesn't read every place that can use a name. So a `let` counts
/// only if its name isn't written again before the end of the outermost
/// function around it, and the new name isn't written anywhere.
fn unused_lets(source: &str) -> Vec<Fix> {
    let (program, mut parser) = parse(source);
    let interner = parser.take_interner();
    let unused = lint_positions(&program, &interner, "W001");
    if unused.is_empty() {
        return Vec::new();
    }
    let tokens = Lexer::new(source).tokenize();
    let mut functions = Vec::new();
    collect_functions(&program.statements, None, &mut functions);

    let mut fixes = Vec::new();
    for (index, pair) in tokens.windows(2).enumerate() {
        let [keyword, name] = pair else { continue };
        if keyword.token_type != TokenType::Let
            || name.token_type != TokenType::Ident
            || !unused.contains(&keyword.position)
        {
            continue;
        }
        let inside = |(start, end): &&(Position, Option<Position>)| {
            is_before(*start, keyword.position)
                && end.is_none_or(|end| is_before(keyword.position, end))
        };
        let Some((_, end)) = functions.iter().find(inside) else { continue };
        let old: &str = &name.literal;
        let new = format!("_{old}");
        let used_again = tokens[index + 2..]
            .iter()
            .take_while(|token| end.is_none_or(|end| is_before(token.position, end)))
            .any(|token| *token.literal == *old);
        if used_again || tokens.iter().any(|token| *token.literal == *new) {
            continue;
        }
        let (Some(start), Some(end)) =
            (position_offset(source, name.position), position_offset(source, name.end_position))
        else {
            continue;
        };
        fixes.push(Fix {
            line: name.position.line,
            description: format!("rename the unused `{old}` to `{new}`"),
            edit: TextEdit { start, end, replacement: new },
        });
    }
    fixes
}

/// The outermost functions, each with the start of what follows it. A function's
/// own span ends with its signature.
fn collect_functions(
    statements: &[Statement],
    after: Option<Position>,
    out: &mut Vec<(Position, Option<Position>)>,
) {
    for (index, statement) in statements.iter().enumerate() {
        let next = statements.get(index + 1).map(|next| next.span().start).or(after);
        match statement {
            Statement::Function { span, .. } => out.push((span.start, next)),
            Statement::Module { body, .. } => collect_functions(&body.statements, next, out),
            _ => {}
        }
    }
}

fn is_before(a: Position, b: Position) -> bool {
    (a.line, a.column) < (b.line, b.column)
}

/// The imports without `exposing` whose name isn't written anywhere else, and
/// that bring no instance into scope.
fn unused_imports(source: &str, graph: &ModuleGraph) -> Vec<ImportFix> {
    let (program, mut parser) = parse(source);
    let interner = parser.take_interner();
    let unused = lint_positions(&program, &interner, "W003");
    if unused.is_empty() {
        return Vec::new();
    }
    let tokens = Lexer::new(source).tokenize();
    let mut imports = Vec::new();
    collect_imports(&program.statements, &mut imports);

    let mut fixes = Vec::new();
    for import in imports {
        let Statement::Import { name, alias, exposing: ImportExposing::None, span, .. } = import
        else {
            continue;
        };
        let module = interner.resolve(*name);
        let binding = match alias {
            Some(alias) => interner.resolve(*alias),
            None => module.rsplit('.').next().unwrap_or(module),
        };
        let written_elsewhere = |token: &Token| {
            *token.literal == *binding
                && (is_before(token.position, span.start) || !is_before(token.position, span.end))
        };
        if !unused.contains(&span.start)
            || tokens.iter().any(written_elsewhere)
            || brings_instances(graph, module)
        {
            continue;
        }
        let (Some(start), Some(end)) =
            (position_offset(source, span.start), position_offset(source, span.end))
        else {
            continue;
        };
        let Some((line_start, line_end)) = own_lines(source, start, end) else { continue };
        fixes.push(ImportFix {
            deletion: Fix {
                line: span.start.line,
                description: format!("remove the unused import `{module}`"),
                edit: TextEdit { start: line_start, end: line_end, replacement: String::new() },
            },
            blank: TextEdit { start, end, replacement: blanked(&source[start..end]) },
        });
    }
    fixes
}

fn collect_imports<'p>(statements: &'p [Statement], out: &mut Vec<&'p Statement>) {
    for statement in statements {
        match statement {
            Statement::Import { .. } => out.push(statement),
            Statement::Module { body, .. } => collect_imports(&body.statements, out),
            _ => {}
        }
    }
}

/// `text` with every character but the line endings turned into a space.
fn blanked(text: &str) -> String {
    text.chars().map(|c| if matches!(c, '\n' | '\r') { c } else { ' ' }).collect()
}

/// The whole lines of `start..end`, or `None` when they hold anything else, such
/// as a comment about the import.
fn own_lines(source: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    let line_start = source[..start].rfind('\n').map_or(0, |newline| newline + 1);
    let line_end = source[end..].find('\n').map_or(source.len(), |newline| end + newline + 1);
    let alone =
        source[line_start..start].trim().is_empty() && source[end..line_end].trim().is_empty();
    alone.then_some((line_start, line_end))
}

/// Whether the module `name`, or one it imports, declares an instance. Nothing
/// in the file names an instance, so removing its import could go unnoticed
/// here and break the modules that import this one.
///
/// The prelude's instances are there without the import, except in the standard
/// library itself, which doesn't get the prelude.
fn brings_instances(graph: &ModuleGraph, name: &str) -> bool {
    let Some(entry) = graph.entry_node() else { return true };
    let Some(edge) = entry.imports.iter().find(|edge| edge.name == name) else { return true };
    let in_prelude = |name: &str| entry.kind != ModuleKind::FlowStdlib && is_prelude_module(name);
    if in_prelude(name) {
        return false;
    }
    let nodes: Vec<&ModuleNode> = graph.topo_order();
    let mut pending = vec![&edge.target_path];
    let mut seen = HashSet::new();
    while let Some(path) = pending.pop() {
        if !seen.insert(path) {
            continue;
        }
        let Some(node) = nodes.iter().find(|node| node.path == *path) else { return true };
        if declares_instance(&node.program.statements) {
            return true;
        }
        pending.extend(
            node.imports
                .iter()
                .filter(|edge| !in_prelude(&edge.name))
                .map(|edge| &edge.target_path),
        );
    }
    false
}

fn declares_instance(statements: &[Statement]) -> bool {
    statements.iter().any(|statement| match statement {
        Statement::Instance { .. } => true,
        Statement::Data { deriving, .. } => !deriving.is_empty(),
        Statement::Module { body, .. } => declares_instance(&body.statements),
        _ => false,
    })
}
