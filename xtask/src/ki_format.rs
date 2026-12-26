//! The form of a known issue: its entry in `docs/known_issues.md` or
//! `docs/known_issues_resolved.md`, and the `@KI-` tags and `_ki` names that
//! point to it. `cargo xtask tidy` fails on anything else, because the sync
//! makes each open entry public as it stands, and because an entry that names
//! no code, or code that has moved, leaves the next reader to search for it.
//!
//! The rules are in `docs/known_issues.md`, "Conventions".

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

const OPEN: &str = "docs/known_issues.md";
const RESOLVED: &str = "docs/known_issues_resolved.md";

/// What an entry's Area says when it can't name a file.
const NOT_TRACED: &str = "the cause isn't traced";
const NOT_BUILT: &str = "not built yet";

/// The repository's files, with the text of its source files.
#[derive(Default)]
pub struct Tree {
    texts: BTreeMap<String, Option<String>>,
}

impl Tree {
    pub fn load(root: &Path) -> Result<Self, String> {
        let output = Command::new("git")
            .current_dir(root)
            .args(["ls-files", "--cached", "--others", "--exclude-standard"])
            .output()
            .map_err(|e| format!("git ls-files: {e}"))?;
        if !output.status.success() {
            return Err(format!("git ls-files: {}", String::from_utf8_lossy(&output.stderr)));
        }
        let mut texts = BTreeMap::new();
        for path in String::from_utf8_lossy(&output.stdout).lines() {
            let file = root.join(path);
            if !file.exists() {
                continue;
            }
            let text = match is_source(path) {
                true => std::fs::read(&file).map_err(|e| format!("{path}: {e}"))?,
                false => Vec::new(),
            };
            let text = is_source(path).then(|| String::from_utf8_lossy(&text).into_owned());
            texts.insert(path.to_string(), text);
        }
        Ok(Self { texts })
    }

    /// The files at `path`: itself, or everything under it when it is a folder.
    fn at<'a>(&'a self, path: &'a str) -> impl Iterator<Item = Option<&'a str>> {
        let path = path.trim_end_matches('/');
        self.texts
            .iter()
            .filter(move |(file, _)| {
                file.strip_prefix(path).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
            .map(|(_, text)| text.as_deref())
    }

    fn has(&self, path: &str) -> bool {
        self.at(path).next().is_some()
    }

    /// Whether `path` starts in one of the repository's own folders, so that
    /// `a/b` in prose isn't taken for a missing file.
    fn in_repository(&self, path: &str) -> bool {
        path.split_once('/').is_some_and(|(folder, _)| self.has(folder))
    }

    /// The files whose tags are checked.
    fn sources(&self) -> impl Iterator<Item = (&str, &str)> {
        self.texts
            .iter()
            .filter(|(path, _)| !path.starts_with("docs/") && !path.starts_with("vendor/"))
            .filter_map(|(path, text)| Some((path.as_str(), text.as_deref()?)))
    }
}

fn is_source(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, end)| matches!(end, "rs" | "c" | "h" | "flx" | "py"))
}

/// One `path:line: what is wrong and what to write` for each problem.
pub fn problems(root: &Path) -> Result<Vec<String>, String> {
    let read = |file| std::fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"));
    Ok(check(&read(OPEN)?, &read(RESOLVED)?, &Tree::load(root)?))
}

fn check(open: &str, resolved: &str, tree: &Tree) -> Vec<String> {
    let mut problems = Vec::new();
    let open = entries(OPEN, "## Open", open, &mut problems);
    let resolved = entries(RESOLVED, "## Resolved", resolved, &mut problems);

    let mut home: BTreeMap<&str, &str> = BTreeMap::new();
    for entry in open.iter().chain(&resolved) {
        if let Some(other) = home.insert(&entry.id, entry.file) {
            entry.report(
                &mut problems,
                0,
                format!("{} is used twice; the other is in {other}", entry.id),
            );
        }
    }
    for entry in &open {
        open_entry(entry, tree, &mut problems);
    }
    for entry in &resolved {
        if !has_outcome(entry.title) {
            entry.report(&mut problems, 0, format!(
                "end the title of {} with ` — FIXED`, `DECIDED`, `NOT REPRODUCIBLE` or `DUPLICATE OF KI-nnn`, and a date like 2026-01-31",
                entry.id
            ));
        }
    }
    for entry in open.iter().chain(&resolved) {
        links(entry, &home, &mut problems);
    }
    let known: BTreeSet<&str> = home.into_keys().collect();
    for (path, text) in tree.sources() {
        tags(path, text, &known, &mut problems);
        test_names(path, text, &known, &mut problems);
    }
    for path in tree.texts.keys() {
        if let Some(id) = ki_in_name(path).filter(|id| !known.contains(id.as_str())) {
            problems.push(format!("{path}: its name cites {id}, which has no entry"));
        }
    }
    problems
}

struct Entry<'a> {
    file: &'static str,
    /// The heading's line number.
    line: usize,
    id: String,
    title: &'a str,
    /// The lines below the heading, and whether each is code.
    body: Vec<(&'a str, bool)>,
}

impl Entry<'_> {
    /// `offset` is the line's place below the heading, which is 0.
    fn report(&self, problems: &mut Vec<String>, offset: usize, problem: String) {
        problems.push(format!("{}:{}: {problem}", self.file, self.line + offset));
    }

    /// Its lines that aren't code, with their offsets.
    fn prose(&self) -> impl Iterator<Item = (usize, &str)> {
        let lines = self.body.iter().enumerate();
        lines.filter(|(_, (_, code))| !code).map(|(index, (line, _))| (index + 1, *line))
    }
}

/// The entries under the `section` heading, with a problem for each heading
/// that isn't an entry's and each entry whose shape is wrong.
fn entries<'a>(
    file: &'static str,
    section: &str,
    text: &'a str,
    problems: &mut Vec<String>,
) -> Vec<Entry<'a>> {
    let mut entries: Vec<Entry<'_>> = Vec::new();
    let mut in_section = false;
    let mut in_code = false;
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let fence = line.trim_start().starts_with("```");
        let code = in_code || fence;
        in_code ^= fence;
        if !code && line.starts_with('#') {
            if line.starts_with("## ") {
                in_section = line == section;
                continue;
            }
            if !in_section {
                continue;
            }
            match heading(line) {
                Ok((id, title)) => {
                    entries.push(Entry { file, line: number, id, title, body: Vec::new() });
                }
                Err(problem) => problems.push(format!("{file}:{number}: {problem}")),
            }
            continue;
        }
        if in_section && let Some(entry) = entries.last_mut() {
            entry.body.push((line, code));
        }
    }
    for entry in &entries {
        if entry.body.first().is_none_or(|(line, _)| !line.is_empty()) {
            entry.report(problems, 0, "leave a blank line after the title".to_string());
        }
        let fences = entry.body.iter().filter(|(line, _)| line.trim_start().starts_with("```"));
        if fences.count() % 2 == 1 {
            entry.report(problems, 0, format!("a code block in {} isn't closed", entry.id));
        }
    }
    entries
}

/// The number and the title of a `### KI-nnn — title` line.
fn heading(line: &str) -> Result<(String, &str), String> {
    let form = "a heading here is an entry's title, `### KI-nnn — title`";
    let (id, title) = line
        .strip_prefix("### ")
        .and_then(|heading| heading.split_once(" — "))
        .filter(|(id, title)| is_ki(id) && !title.trim().is_empty())
        .ok_or(form)?;
    if title.ends_with('.') {
        return Err(format!("the title of {id} ends with a full stop; leave it out"));
    }
    Ok((id.to_string(), title))
}

fn is_ki(id: &str) -> bool {
    id.strip_prefix("KI-").is_some_and(|n| n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit()))
}

fn has_outcome(title: &str) -> bool {
    let Some((_, end)) = title.rsplit_once(" — ") else { return false };
    let Some((outcome, date)) = end.rsplit_once(' ') else { return false };
    let known = matches!(outcome, "FIXED" | "DECIDED" | "NOT REPRODUCIBLE")
        || outcome.strip_prefix("DUPLICATE OF ").is_some_and(is_ki);
    known && is_date(date)
}

fn is_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let [year, month, day] = parts[..] else { return false };
    let number = |part: &str, length: usize| {
        (part.len() == length).then(|| part.parse::<u32>().ok()).flatten().unwrap_or(0)
    };
    number(year, 4) >= 2020
        && (1..=12).contains(&number(month, 2))
        && (1..=31).contains(&number(day, 2))
}

fn open_entry(entry: &Entry<'_>, tree: &Tree, problems: &mut Vec<String>) {
    let id = &entry.id;
    if has_outcome(entry.title) {
        entry.report(problems, 0, format!("{id} is resolved; move it to {RESOLVED}"));
    }
    line_references(entry, tree, problems);
    let Some((offset, line)) = entry.prose().find(|(_, line)| !line.is_empty()) else {
        entry.report(problems, 0, format!("{id} has no text"));
        return;
    };
    if entry.prose().any(|(below, line)| below == offset + 1 && !line.is_empty()) {
        entry.report(
            problems,
            offset,
            format!("write the fields of {id} on one line, with a blank line after it"),
        );
        return;
    }
    if entry.body[offset..].iter().all(|(line, _)| line.is_empty()) {
        entry.report(problems, 0, format!("{id} says nothing after its fields"));
    }
    let fields = fields(line);
    let names: Vec<&str> = fields.iter().map(|(name, _)| *name).collect();
    let (["Severity", "Area", "Verified"] | ["Severity", "Area", "Verified", "From"]) = names[..]
    else {
        entry.report(problems, offset, format!(
            "start {id} with `**Severity:** … · **Area:** … · **Verified:** … · **From:** …`, where From may be left out"
        ));
        return;
    };
    if let Some(problem) = severity_problem(fields[0].1) {
        entry.report(problems, offset, format!("{id}: {problem}"));
    }
    if !fields[2].1.get(..10).is_some_and(is_date) {
        entry.report(problems, offset, format!("{id}: start Verified with a date like 2026-01-31"));
    }
    for problem in area_problems(fields[1].1, tree) {
        entry.report(problems, offset, format!("{id}: {problem}"));
    }
}

/// The names and values of a `**Name:** value · **Name:** value` line.
fn fields(line: &str) -> Vec<(&str, &str)> {
    let Some(line) = line.strip_prefix("**") else { return Vec::new() };
    line.split(" · **").map(|field| field.split_once(":** ").unwrap_or((field, ""))).collect()
}

fn severity_problem(severity: &str) -> Option<&'static str> {
    let (word, reason) = severity.split_once(' ').unwrap_or((severity, ""));
    let bracketed = reason.starts_with('(') && reason.ends_with(')');
    match word {
        "High" if reason.is_empty() => {
            Some("say why it is High, as in `High (a silent wrong answer)`")
        }
        "High" | "Medium" | "Low" if reason.is_empty() || bracketed => None,
        _ => Some("Severity is High, Medium or Low, then the reason in brackets"),
    }
}

/// Area must lead to code that is there: a file or a folder, and each name in
/// backticks in one of them. A name survives the edits that move its line.
fn area_problems(area: &str, tree: &Tree) -> Vec<String> {
    let mut problems = Vec::new();
    let mut paths = Vec::new();
    let mut names = Vec::new();
    for span in area.split('`').skip(1).step_by(2) {
        let path = span.split(':').next().unwrap_or_default();
        if tree.in_repository(path) {
            if tree.has(path) {
                paths.push(path);
            } else {
                problems.push(format!("Area names `{path}`, which doesn't exist"));
            }
        } else if let Some(name) = identifier(span) {
            names.push(name);
        }
    }
    if paths.is_empty() {
        if problems.is_empty() && !area.contains(NOT_TRACED) && !area.contains(NOT_BUILT) {
            problems.push(format!(
                "Area names no code; add the function and its file, as in `infer_call` and `src/ast/type_infer/`, or say \"{NOT_TRACED}\" or \"{NOT_BUILT}\""
            ));
        }
        return problems;
    }
    for name in names {
        // A file whose text isn't loaded may hold the name.
        let found = paths
            .iter()
            .flat_map(|path| tree.at(path))
            .any(|text| text.is_none_or(|text| has_word(text, name)));
        if !found {
            problems.push(format!(
                "Area names `{name}`, which isn't in {}; it may have been renamed or moved",
                paths.join(" or ")
            ));
        }
    }
    problems
}

/// The last part of `a`, `a::b` or `a()`.
fn identifier(span: &str) -> Option<&str> {
    let name = span.trim_end_matches("()").rsplit("::").next()?;
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (name.len() > 1 && !name.starts_with(|c: char| c.is_ascii_digit()) && name.chars().all(is_word))
        .then_some(name)
}

fn has_word(text: &str, word: &str) -> bool {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(word).any(|(at, _)| {
        !text[..at].ends_with(is_word) && !text[at + word.len()..].starts_with(is_word)
    })
}

/// `src/vm/mod.rs:740` must be a line that exists.
fn line_references(entry: &Entry<'_>, tree: &Tree, problems: &mut Vec<String>) {
    for (offset, line) in entry.prose() {
        for span in line.split('`').skip(1).step_by(2) {
            let Some((path, rest)) = span.split_once(':') else { continue };
            let digits = rest.split(|c: char| !c.is_ascii_digit()).next().unwrap_or_default();
            let Ok(number) = digits.parse::<usize>() else { continue };
            if !tree.in_repository(path) {
                continue;
            }
            let lines = match tree.texts.get(path) {
                None => 0,
                Some(None) => continue,
                Some(Some(text)) => text.lines().count(),
            };
            if number > lines {
                entry.report(problems, offset, format!("`{path}` has no line {number}"));
            }
        }
    }
}

/// A link to a KI must lead to the file its entry is in, which changes when
/// the entry is resolved.
fn links(entry: &Entry<'_>, home: &BTreeMap<&str, &str>, problems: &mut Vec<String>) {
    for (offset, line) in entry.prose() {
        for (at, _) in line.match_indices("](") {
            let Some(target) = line[at + 2..].split(')').next() else { continue };
            let Some((file, anchor)) = target.split_once('#') else { continue };
            let leads_to = match file {
                "" => entry.file,
                "known_issues.md" => OPEN,
                "known_issues_resolved.md" => RESOLVED,
                _ => continue,
            };
            let id = anchor.to_uppercase();
            if !id.starts_with("KI-") {
                continue;
            }
            match home.get(id.as_str()) {
                Some(file) if *file == leads_to => {}
                Some(file) => entry.report(
                    problems,
                    offset,
                    format!(
                        "{id} is in {file}; link to `{}#{anchor}`",
                        if *file == entry.file { "" } else { file.trim_start_matches("docs/") }
                    ),
                ),
                None => entry.report(problems, offset, format!("{id} has no entry")),
            }
        }
    }
}

/// Each tag in `text` is `@KI-nnn: reason`, or a list of them before one
/// reason, and has an entry.
fn tags(path: &str, text: &str, known: &BTreeSet<&str>, problems: &mut Vec<String>) {
    for (index, line) in text.lines().enumerate() {
        let mut report =
            |problem: String| problems.push(format!("{path}:{}: {problem}", index + 1));
        for (at, _) in line.match_indices("@KI") {
            let tag = &line[at + 1..];
            // `@KI-nnn` in a message or a comment about tags has no number.
            if !tag.chars().skip(2).take(2).any(|c| c.is_ascii_digit()) {
                continue;
            }
            let id: &str = tag.get(..6).unwrap_or(tag);
            let rest = &tag[id.len()..];
            if !is_ki(id) || rest.starts_with(|c: char| c.is_ascii_digit()) {
                report("a tag's number has three digits, `@KI-nnn: reason`".to_string());
            } else if !known.contains(id) {
                report(format!("the tag cites {id}, which has no entry; file it first"));
            } else if !rest.starts_with(", @KI-")
                && !rest.strip_prefix(": ").is_some_and(|reason| !reason.trim().is_empty())
            {
                report(format!("write the tag as `@{id}: reason`"));
            }
        }
    }
}

/// A Rust test named `…_kiNNN` cites an issue as a tag does.
fn test_names(path: &str, text: &str, known: &BTreeSet<&str>, problems: &mut Vec<String>) {
    if !path.ends_with(".rs") {
        return;
    }
    for (index, line) in text.lines().enumerate() {
        let Some(name) = line.trim_start().strip_prefix("fn ") else { continue };
        let name = name.split('(').next().unwrap_or_default();
        if let Some(id) = ki_in_name(name).filter(|id| !known.contains(id.as_str())) {
            problems.push(format!("{path}:{}: `{name}` cites {id}, which has no entry", index + 1));
        }
    }
}

/// The KI that a name with `_ki354` in it cites.
fn ki_in_name(name: &str) -> Option<String> {
    name.match_indices("_ki").find_map(|(at, _)| {
        let digits: String = name[at + 3..].chars().take_while(char::is_ascii_digit).collect();
        (digits.len() == 3).then(|| format!("KI-{digits}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELDS: &str = "**Severity:** High (silent) · **Area:** the parser (`parse_it`, `src/parser.rs`) · **Verified:** 2026-01-31 (abc) · **From:** a probe";

    fn tree() -> Tree {
        let file = |path: &str, text: &str| (path.to_string(), Some(text.to_string()));
        Tree {
            texts: BTreeMap::from([
                file("src/parser.rs", "fn parse_it() {}\nfn other() {}\n"),
                file("src/vm/mod.rs", "fn run() {}\n"),
                ("docs/a.md".to_string(), None),
            ]),
        }
    }

    /// The problems of an open entry with these fields and this text.
    fn open_problems(fields: &str, text: &str) -> Vec<String> {
        let open =
            format!("# T\n### Not an entry\n## Open\n\n### KI-001 — A\n\n{fields}\n\n{text}\n");
        check(&open, "## Resolved\n\n### KI-002 — B — FIXED 2026-01-02\n\nText.\n", &tree())
    }

    #[track_caller]
    fn one(problems: Vec<String>, line: usize, part: &str) {
        assert_eq!(problems.len(), 1, "{problems:#?}");
        assert!(problems[0].starts_with(&format!("{OPEN}:{line}: ")), "{problems:?}");
        assert!(problems[0].contains(part), "{problems:?}");
    }

    #[test]
    fn a_well_formed_entry_has_no_problems() {
        let text = "See [KI-002](known_issues_resolved.md#ki-002) and `src/parser.rs:2`.\n\n```sh\n# a comment\n### KI-9 no\n```";
        assert_eq!(open_problems(FIELDS, text), [""; 0]);
        let no_from = FIELDS.replace(" · **From:** a probe", "");
        assert_eq!(open_problems(&no_from, "Text."), [""; 0]);
    }

    #[test]
    fn a_title_has_a_number_a_dash_and_no_full_stop() {
        for line in ["### KI-01 — A", "### KI-001 - A", "### Other", "#### Cause"] {
            assert!(heading(line).unwrap_err().contains("### KI-nnn"), "{line}");
        }
        assert!(heading("### KI-001 — A.").unwrap_err().contains("full stop"));
        let twice = format!("## Open\n\n### KI-002 — A\n\n{FIELDS}\n\nText.\n");
        let resolved = "## Resolved\n\n### KI-002 — B — FIXED 2026-01-02\n\nText.\n";
        assert!(check(&twice, resolved, &tree())[0].contains("used twice"));
    }

    #[test]
    fn the_fields_have_one_order_and_one_line() {
        let swapped = "**Area:** x · **Severity:** Low · **Verified:** 2026-01-31";
        one(open_problems(swapped, "Text."), 7, "start KI-001 with");
        one(open_problems("Just text.", "Text."), 7, "start KI-001 with");
        one(open_problems(&FIELDS.replace(" · **Ver", " ·\n**Ver"), "Text."), 7, "one line");
        one(open_problems(FIELDS, ""), 5, "says nothing");
    }

    #[test]
    fn each_field_has_its_form() {
        let with = |from: &str, to: &str| open_problems(&FIELDS.replace(from, to), "Text.");
        one(with("High (silent)", "High"), 7, "say why");
        one(with("High (silent)", "Huge"), 7, "High, Medium or Low");
        one(with("High (silent)", "Low, slow"), 7, "High, Medium or Low");
        assert_eq!(with("High (silent)", "Low"), [""; 0]);
        one(with("2026-01-31", "yesterday"), 7, "date");
        one(with("2026-01-31", "2026-13-31"), 7, "date");
    }

    #[test]
    fn area_leads_to_code_that_is_there() {
        let area = |area: &str| area_problems(area, &tree());
        assert_eq!(area("parsing (`parse_it`, `src/`)"), [""; 0]);
        assert_eq!(area("parsing (`Parser::parse_it()`, `src/parser.rs`)"), [""; 0]);
        assert_eq!(area("the VM; the cause isn't traced"), [""; 0]);
        assert_eq!(area("`Flow.Fs`, not built yet"), [""; 0]);
        assert!(area("the VM")[0].contains("names no code"));
        assert!(area("`src/gone.rs`")[0].contains("doesn't exist"));
        assert!(area("`parse`, `src/parser.rs`")[0].contains("renamed or moved"));
        assert!(area("`run`, `src/parser.rs`")[0].contains("isn't in src/parser.rs"));
    }

    #[test]
    fn a_line_number_must_exist() {
        one(open_problems(FIELDS, "At `src/parser.rs:3`."), 9, "no line 3");
        one(open_problems(FIELDS, "At `src/gone.rs:1`."), 9, "no line 1");
    }

    #[test]
    fn a_link_leads_to_the_file_the_entry_is_in() {
        one(open_problems(FIELDS, "A\n[KI-002](#ki-002)"), 10, "known_issues_resolved.md#ki-002");
        one(open_problems(FIELDS, "[KI-003](#ki-003)"), 9, "has no entry");
        one(open_problems(FIELDS, "[KI-001](known_issues_resolved.md#ki-001)"), 9, "`#ki-001`");
    }

    #[test]
    fn a_code_block_is_closed() {
        let problems = open_problems(FIELDS, "```flux\nlet a = 1");
        assert!(problems.iter().any(|p| p.contains("isn't closed")), "{problems:?}");
    }

    #[test]
    fn a_resolved_title_says_how_and_when() {
        for title in [
            "A — FIXED 2026-01-31",
            "A — b — DECIDED 2026-01-31",
            "A — NOT REPRODUCIBLE 2026-01-31",
            "A — DUPLICATE OF KI-001 2026-01-31",
        ] {
            assert!(has_outcome(title), "{title}");
        }
        for title in ["A", "A — FIXED", "A — fixed 2026-01-31", "A — FIXED, verified 2026-01-31"]
        {
            assert!(!has_outcome(title), "{title}");
        }
        let open = format!("## Open\n\n### KI-001 — A — FIXED 2026-01-31\n\n{FIELDS}\n\nText.\n");
        one(check(&open, "", &tree()), 3, "move it to");
    }

    #[test]
    fn a_tag_has_an_entry_and_a_reason() {
        // Built here, or this file's own tags would be checked too.
        let tag = |rest: &str| {
            let mut problems = Vec::new();
            tags(
                "a.rs",
                &format!("// @{rest}"),
                &BTreeSet::from(["KI-001", "KI-002"]),
                &mut problems,
            );
            problems
        };
        assert_eq!(tag("KI-001: why"), [""; 0]);
        assert_eq!(tag(&format!("KI-001, @{}: why", "KI-002")), [""; 0]);
        assert_eq!(tag("KI-nnn is the form"), [""; 0]);
        for (bad, part) in [
            ("KI-001", "`@KI-001: reason`"),
            ("KI-001).", "`@KI-001: reason`"),
            ("KI-001:", "`@KI-001: reason`"),
            ("KI-01: why", "three digits"),
            ("KI-0011: why", "three digits"),
            ("KI001: why", "three digits"),
            ("KI-009: why", "no entry"),
        ] {
            let problems = tag(bad);
            assert_eq!(problems.len(), 1, "{bad}: {problems:?}");
            assert!(
                problems[0].starts_with("a.rs:1: ") && problems[0].contains(part),
                "{problems:?}"
            );
        }
    }

    #[test]
    fn a_name_that_cites_a_ki_needs_its_entry() {
        assert_eq!(ki_in_name("tests/parity/a_ki354.flx"), Some("KI-354".to_string()));
        assert_eq!(ki_in_name("a_kind"), None);
        let mut problems = Vec::new();
        test_names("a.rs", "    fn it_works_ki777() {", &BTreeSet::new(), &mut problems);
        assert_eq!(problems.len(), 1);
    }
}
