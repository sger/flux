//! `docs/known_issues.md` and `docs/known_issues_resolved.md`: which KIs are
//! open, how severe each is, and which fixture files each entry cites.

use std::{collections::BTreeMap, fs, path::Path};

/// The first word of an entry's `**Severity:**`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    High,
    Medium,
    Low,
}

/// One `### KI-nnn — title` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub id: String,
    pub title: String,
    pub open: bool,
    /// `None` when the entry has no severity line, which only a resolved one
    /// may lack.
    pub severity: Option<Severity>,
    /// Its severity line says that nothing reports the failure.
    pub silent: bool,
    /// The entry's Markdown, without its heading.
    pub text: String,
    /// The `.flx` paths the entry mentions, under `examples/`, `tests/` or
    /// `lib/`.
    pub files: Vec<String>,
}

/// The issues and, for each cited file, the issues that cite it.
#[derive(Debug, Default)]
pub struct KnownIssues {
    pub issues: Vec<Issue>,
    by_file: BTreeMap<String, Vec<usize>>,
}

impl KnownIssues {
    /// The entries of both files. The resolved file keeps its entries under a
    /// `## Resolved` heading, which is what marks them resolved here.
    pub fn load(root: &Path) -> Result<Self, String> {
        let mut text = String::new();
        for file in ["docs/known_issues.md", "docs/known_issues_resolved.md"] {
            text += &fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"))?;
            text.push('\n');
        }
        Ok(Self::parse(&text))
    }

    pub fn parse(text: &str) -> Self {
        let issues = parse_issues(text);
        let mut by_file: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, issue) in issues.iter().enumerate() {
            for file in &issue.files {
                by_file.entry(file.clone()).or_default().push(index);
            }
        }
        Self { issues, by_file }
    }

    pub fn get(&self, id: &str) -> Option<&Issue> {
        self.issues.iter().find(|issue| issue.id == id)
    }

    /// The issues whose entries cite `file`.
    pub fn citing(&self, file: &str) -> impl Iterator<Item = &Issue> {
        self.by_file.get(file).into_iter().flatten().map(|&index| &self.issues[index])
    }
}

/// An entry is resolved when it sits under `## Resolved`, or when its heading
/// says `FIXED` or `NOT REPRODUCIBLE`, which some entries under `## Open` do.
fn parse_issues(text: &str) -> Vec<Issue> {
    let mut issues: Vec<Issue> = Vec::new();
    let mut in_resolved = false;
    let mut in_entry = false;
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        } else if !in_code && (line.starts_with("# ") || line.starts_with("## ")) {
            if let Some(section) = line.strip_prefix("## ") {
                in_resolved = section.trim().starts_with("Resolved");
            }
            in_entry = false;
            continue;
        }
        if !in_code
            && let Some(heading) = line.strip_prefix("### ")
            && heading.starts_with("KI-")
        {
            let id: String =
                heading.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            let title = heading[id.len()..].trim_start_matches([' ', '—', '-']).to_string();
            let upper = heading.to_uppercase();
            let resolved =
                in_resolved || upper.contains("FIXED") || upper.contains("NOT REPRODUCIBLE");
            issues.push(Issue {
                id,
                title,
                open: !resolved,
                severity: None,
                silent: false,
                text: String::new(),
                files: Vec::new(),
            });
            in_entry = true;
            continue;
        }
        if in_entry && let Some(issue) = issues.last_mut() {
            issue.text += line;
            issue.text.push('\n');
            for file in cited_files(line) {
                if !issue.files.contains(&file) {
                    issue.files.push(file);
                }
            }
        }
    }
    for issue in &mut issues {
        issue.text = issue.text.trim().trim_end_matches("\n---").trim_end().to_string();
        (issue.severity, issue.silent) = severity(&issue.text);
    }
    issues
}

/// The severity an entry opens with, and whether what follows it, up to the
/// next field, calls the failure silent.
fn severity(text: &str) -> (Option<Severity>, bool) {
    let Some(rest) = text.strip_prefix("**Severity:**") else { return (None, false) };
    let field = rest.split(" · **").next().unwrap_or_default().trim();
    let severity = [("High", Severity::High), ("Medium", Severity::Medium), ("Low", Severity::Low)]
        .into_iter()
        .find_map(|(word, severity)| field.starts_with(word).then_some(severity));
    (severity, field.contains("silent"))
}

/// The corpus paths in `line`: each run of path characters ending in `.flx`
/// that starts with `examples/`, `tests/` or `lib/`.
fn cited_files(line: &str) -> Vec<String> {
    let is_path_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-');
    let mut files = Vec::new();
    for (end, _) in line.match_indices(".flx") {
        let end = end + ".flx".len();
        let start = line[..end]
            .char_indices()
            .rev()
            .take_while(|&(_, c)| is_path_char(c))
            .last()
            .map_or(end, |(at, _)| at);
        // Markdown links from docs/ reach the corpus as `../examples/…`.
        let path = line[start..end].trim_start_matches(['.', '/']);
        if ["examples/", "tests/", "lib/"].iter().any(|root| path.starts_with(root)) {
            files.push(path.to_string());
        }
    }
    files
}

/// The first `KI-nnn` in `text`.
pub fn ki_in(text: &str) -> Option<String> {
    let at = text.find("KI-")?;
    let digits: String = text[at + 3..].chars().take_while(char::is_ascii_digit).collect();
    (!digits.is_empty()).then(|| format!("KI-{digits}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_files_are_read_and_no_number_is_in_both() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let known = KnownIssues::load(root).unwrap();
        assert!(!known.get("KI-010").unwrap().open, "it is in the resolved file");
        assert!(known.issues.iter().any(|issue| issue.open));
        let ids: std::collections::BTreeSet<&str> =
            known.issues.iter().map(|issue| issue.id.as_str()).collect();
        assert_eq!(ids.len(), known.issues.len(), "a KI number is used twice");
    }

    const DOC: &str = "\
# Known issues
## Open
### KI-102 — Effects leak under --no-cache
**Severity:** Medium · **Area:** VM
Fixture: `tests/programs/type_classes/console_logger_example.flx` and
tests/parity/foo.flx:12, and [c](../examples/c.flx).
### KI-011 — Old bug — FIXED 2026-01-02
See examples/a.flx.
## Resolved
### KI-038 — Resolved without a marker
Was in ./examples/b.flx
";

    #[test]
    fn open_and_resolved_entries_with_their_files() {
        let known = KnownIssues::parse(DOC);
        let ids: Vec<(&str, bool)> = known.issues.iter().map(|i| (i.id.as_str(), i.open)).collect();
        assert_eq!(ids, [("KI-102", true), ("KI-011", false), ("KI-038", false)]);
        let ki102 = known.get("KI-102").expect("parsed");
        assert_eq!(ki102.title, "Effects leak under --no-cache");
        assert_eq!((ki102.severity, ki102.silent), (Some(Severity::Medium), false));
        assert!(ki102.text.starts_with("**Severity:** Medium"), "{}", ki102.text);
        assert!(ki102.text.ends_with("[c](../examples/c.flx)."), "{}", ki102.text);
        assert_eq!(
            ki102.files,
            [
                "tests/programs/type_classes/console_logger_example.flx",
                "tests/parity/foo.flx",
                "examples/c.flx"
            ]
        );
        let citing: Vec<&str> = known.citing("examples/b.flx").map(|i| i.id.as_str()).collect();
        assert_eq!(citing, ["KI-038"]);
    }

    #[test]
    fn a_heading_ends_an_entry_but_a_comment_in_code_does_not() {
        let known = KnownIssues::parse(
            "## Open\n### KI-001 — A\nRun:\n```sh\n# build\n## twice\n### KI-nnn — title\n```\nDone.\n# Resolved known issues\nIntro.\n## Resolved\n### KI-002 — B\n",
        );
        assert_eq!(
            known.issues[0].text,
            "Run:\n```sh\n# build\n## twice\n### KI-nnn — title\n```\nDone."
        );
        assert!(known.issues[0].open && !known.issues[1].open);
    }

    #[test]
    fn silent_is_read_from_the_severity_alone() {
        let line = "**Severity:** High (a silent wrong answer) · **Area:** VM";
        assert_eq!(severity(line), (Some(Severity::High), true));
        let line = "**Severity:** Low (slower) · **Area:** a silent cast";
        assert_eq!(severity(line), (Some(Severity::Low), false));
        assert_eq!(severity("It prints 1."), (None, false));
    }

    #[test]
    fn a_ki_is_found_inside_a_reason() {
        assert_eq!(ki_in("skip-way: KI-104 dictionary"), Some("KI-104".to_string()));
        assert_eq!(ki_in("no issue here"), None);
        assert_eq!(ki_in("KI-"), None);
    }
}
