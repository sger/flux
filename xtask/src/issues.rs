//! `cargo xtask issues sync`: a GitHub issue for each open KI, so the list can
//! be filtered, planned in milestones and commented on.
//!
//! `docs/known_issues.md` stays the source. The copy goes one way, and the
//! sync touches only issues labelled `known-issue`, which it finds again by
//! the KI number at the start of their titles. Comments, milestones and every
//! label it doesn't own are left as they are.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

use crate::census::{Issue, KnownIssues, Severity, ki_in};

pub struct Options {
    /// One KI's number, to look at or change nothing else.
    pub only: Option<String>,
    pub apply: bool,
}

const KNOWN_ISSUE: &str = "known-issue";
const SILENT: &str = "silent-wrong-answer";

/// Each label's name, color and description. The sync puts all but the last
/// two on issues; those are for reports from outside, and the bug form can't
/// use a label that doesn't exist.
const LABELS: [(&str, &str, &str); 7] = [
    (KNOWN_ISSUE, "bfd4f2", "Copied from docs/known_issues.md, which is where to edit it"),
    ("severity: high", "b60205", "A silent wrong answer, or a workaround is needed to go on"),
    ("severity: medium", "fbca04", "A loud failure, or a limitation with a known workaround"),
    ("severity: low", "c2e0c6", "A papercut, or a question with no cost today"),
    (SILENT, "5319e7", "The program goes wrong and nothing says so"),
    ("needs triage", "ededed", "A report nobody has reproduced yet"),
    ("needs info", "d4c5f9", "Waiting for details from the person who reported it"),
];
const OWNED: usize = 5;

/// GitHub asks for a second between writes, and slows down a client that
/// makes many of them faster.
const PAUSE: Duration = Duration::from_secs(1);

/// GitHub's limit on the length of an issue's text.
const MAX_BODY: usize = 65_536;

/// What an issue should say.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Draft {
    title: String,
    body: String,
    labels: Vec<&'static str>,
}

/// An issue as GitHub has it.
#[derive(Debug, Clone)]
struct Remote {
    number: u64,
    title: String,
    body: String,
    open: bool,
    labels: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Create,
    /// The issue's number, what differs, and every label it should end with.
    Update(u64, Vec<&'static str>, Vec<String>),
    Close(u64),
}

#[derive(Debug, PartialEq, Eq)]
struct Change {
    id: String,
    draft: Draft,
    action: Action,
}

pub fn sync(root: &Path, options: &Options) -> Result<bool, String> {
    let known = KnownIssues::load(root)?;
    if let Some(id) = &options.only
        && known.get(id).is_none()
    {
        return Err(format!("{id} is in neither known-issues file"));
    }
    let github = GitHub { root };
    let url = github.url()?;
    let mut changes = match plan(&known, &github.known_issues()?, &url) {
        Ok(changes) => changes,
        Err(problems) => {
            for problem in problems {
                println!("issues: {problem}");
            }
            return Ok(false);
        }
    };
    if let Some(id) = &options.only {
        changes.retain(|change| change.id == *id);
        let issue = known.get(id).expect("checked above");
        let draft = draft(issue, &known, &url);
        println!("{}\n{}\n\n{}\n", draft.title, draft.labels.join(", "), draft.body);
    }
    for change in &changes {
        println!("{}", describe(change));
    }
    let count = |of: fn(&Action) -> bool| changes.iter().filter(|c| of(&c.action)).count();
    println!(
        "issues: {} to create, {} to update, {} to close{}",
        count(|a| matches!(a, Action::Create)),
        count(|a| matches!(a, Action::Update(..))),
        count(|a| matches!(a, Action::Close(_))),
        if options.apply || changes.is_empty() { "" } else { "; --apply makes the changes" },
    );
    if options.apply {
        github.create_missing_labels()?;
        for (index, change) in changes.iter().enumerate() {
            let number = github.apply(change).map_err(|e| {
                format!(
                    "{}: {e}\n{index} of {} changes are made; wait a minute, since GitHub's list is slow to show a new issue, then run it again for the rest",
                    change.id,
                    changes.len()
                )
            })?;
            println!("done: {} is #{number}", change.id);
        }
    }
    Ok(true)
}

fn describe(change: &Change) -> String {
    let title = &change.draft.title;
    match &change.action {
        Action::Create => format!("create  {title}  [{}]", change.draft.labels.join(", ")),
        Action::Update(number, what, _) => {
            format!("update  #{number} {title}  ({})", what.join(", "))
        }
        Action::Close(number) => format!("close   #{number} {title}"),
    }
}

/// An issue's label comes from its KI's severity, so nothing is planned while
/// an open one has none.
fn without_severity(known: &KnownIssues) -> Vec<String> {
    known
        .issues
        .iter()
        .filter(|issue| issue.open && issue.severity.is_none())
        .map(|issue| {
            format!(
                "docs/known_issues.md: {} is open and doesn't start with `**Severity:** High`, `Medium` or `Low`",
                issue.id
            )
        })
        .collect()
}

/// The changes that make GitHub match the files, in KI order, or the reasons
/// why nothing should be written.
fn plan(known: &KnownIssues, remotes: &[Remote], url: &str) -> Result<Vec<Change>, Vec<String>> {
    let mut problems = without_severity(known);
    let mut by_id: BTreeMap<String, &Remote> = BTreeMap::new();
    for remote in remotes {
        let id = remote.title.split(':').next().and_then(ki_in);
        let Some(id) = id.filter(|id| known.get(id).is_some()) else {
            problems.push(format!(
                "#{} is labelled {KNOWN_ISSUE}, but \"{}\" doesn't start with the number of a KI in either file",
                remote.number, remote.title
            ));
            continue;
        };
        if let Some(other) = by_id.insert(id.clone(), remote) {
            problems.push(format!("#{} and #{} are both for {id}", other.number, remote.number));
        }
    }

    let mut changes = Vec::new();
    for issue in &known.issues {
        let draft = draft(issue, known, url);
        if issue.open && draft.body.chars().count() > MAX_BODY {
            problems.push(format!("{} is longer than GitHub's {MAX_BODY} characters", issue.id));
        }
        let action = match (issue.open, by_id.get(&issue.id)) {
            (true, None) => Action::Create,
            (true, Some(remote)) => match update(&draft, remote) {
                Some(action) => action,
                None => continue,
            },
            (false, Some(remote)) if remote.open => Action::Close(remote.number),
            (false, _) => continue,
        };
        changes.push(Change { id: issue.id.clone(), draft, action });
    }
    changes.sort_by(|a, b| a.id.cmp(&b.id));
    if problems.is_empty() { Ok(changes) } else { Err(problems) }
}

fn update(draft: &Draft, remote: &Remote) -> Option<Action> {
    let owned = |label: &str| LABELS[..OWNED].iter().any(|(name, ..)| *name == label);
    let mut labels: Vec<String> = draft.labels.iter().map(|label| label.to_string()).collect();
    labels.extend(remote.labels.iter().filter(|label| !owned(label)).cloned());
    let same_labels = labels.len() == remote.labels.len()
        && labels.iter().all(|label| remote.labels.contains(label));
    // An edit in the browser turns line breaks into CRLF.
    let same_body = remote.body.replace('\r', "").trim() == draft.body.trim();
    let what: Vec<&str> = [
        (!remote.open, "reopen"),
        (remote.title != draft.title, "title"),
        (!same_body, "text"),
        (!same_labels, "labels"),
    ]
    .into_iter()
    .filter_map(|(differs, name)| differs.then_some(name))
    .collect();
    (!what.is_empty()).then_some(Action::Update(remote.number, what, labels))
}

fn draft(issue: &Issue, known: &KnownIssues, url: &str) -> Draft {
    let mut labels = vec![KNOWN_ISSUE];
    labels.extend(issue.severity.map(|severity| match severity {
        Severity::High => "severity: high",
        Severity::Medium => "severity: medium",
        Severity::Low => "severity: low",
    }));
    if issue.silent && issue.severity == Some(Severity::High) {
        labels.push(SILENT);
    }
    let body = full_links(&unwrapped(&issue.text), known, url);
    Draft { title: format!("{}: {}", issue.id, issue.title), body, labels }
}

fn file(issue: &Issue) -> &'static str {
    if issue.open { "docs/known_issues.md" } else { "docs/known_issues_resolved.md" }
}

/// The entry's heading on GitHub, whose anchor is the whole heading in
/// lowercase, without punctuation and with a hyphen for each space.
fn entry_url(issue: &Issue, url: &str) -> String {
    let anchor: String = format!("{} — {}", issue.id, issue.title)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .map(|c| if c == ' ' { '-' } else { c })
        .collect();
    format!("{url}/blob/main/{}#{anchor}", file(issue))
}

/// The text with each paragraph and list item on one line. GitHub shows every
/// line break of an issue, unlike those of a file.
fn unwrapped(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut in_code = false;
    let mut joins = false;
    for line in text.lines() {
        let content = line.trim();
        if content.starts_with("```") {
            in_code = !in_code;
            joins = false;
        } else if in_code || content.is_empty() {
            joins = false;
        } else if joins && !starts_block(content) {
            let last = lines.last_mut().expect("a line to join to");
            last.push(' ');
            last.push_str(content);
            continue;
        } else {
            joins = !content.starts_with(['|', '#']) && content != "---";
        }
        lines.push(if in_code { line.to_string() } else { line.trim_end().to_string() });
    }
    lines.join("\n")
}

fn starts_block(content: &str) -> bool {
    let digits = content.chars().take_while(char::is_ascii_digit).count();
    content.starts_with(['|', '#', '>'])
        || ["- ", "* "].iter().any(|marker| content.starts_with(marker))
        || content == "---"
        || ((1..=2).contains(&digits) && content[digits..].starts_with(". "))
}

/// The text with its links to files in the repository, which are relative to
/// `docs/`, as links to `main`. Code is left alone.
fn full_links(text: &str, known: &KnownIssues, url: &str) -> String {
    let mut out = String::new();
    let mut in_block = false;
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        if line.trim_start().starts_with("```") {
            in_block = !in_block;
        }
        let mut rest = line;
        let mut in_code = false;
        while let Some(at) = rest.find(['`', ']']) {
            if rest[at..].starts_with('`') {
                in_code = !in_code;
            } else if !in_code
                && !in_block
                && let Some(target) = rest[at..].strip_prefix("](")
                && let Some(end) = target.find(')')
            {
                out.push_str(&rest[..at + 2]);
                out.push_str(&full_link(&target[..end], known, url));
                rest = &target[end..];
                continue;
            }
            out.push_str(&rest[..=at]);
            rest = &rest[at + 1..];
        }
        out.push_str(rest);
    }
    out
}

fn full_link(target: &str, known: &KnownIssues, url: &str) -> String {
    if target.contains("://") {
        return target.to_string();
    }
    let (path, anchor) = target.split_once('#').unwrap_or((target, ""));
    let to_known_issues = matches!(path, "" | "known_issues.md" | "known_issues_resolved.md");
    // `#ki-039` isn't an anchor GitHub makes, and the entry may have moved to
    // the other file since the link was written.
    if to_known_issues && let Some(issue) = known.get(&anchor.to_uppercase()) {
        return entry_url(issue, url);
    }
    let path = match path.strip_prefix("../") {
        Some(from_root) => from_root.to_string(),
        None if path.is_empty() => "docs/known_issues.md".to_string(),
        None => format!("docs/{path}"),
    };
    let anchor = if anchor.is_empty() { String::new() } else { format!("#{anchor}") };
    format!("{url}/blob/main/{path}{anchor}")
}

/// The repository's issues, through the `gh` command, which is signed in on
/// the maintainer's machine and on GitHub's runners. It fills in `{owner}` and
/// `{repo}` from the clone it runs in.
struct GitHub<'a> {
    root: &'a Path,
}

impl GitHub<'_> {
    fn url(&self) -> Result<String, String> {
        let repo = self.gh(&["repo", "view", "--json", "url"], None)?;
        text(&repo, "url")
    }

    fn known_issues(&self) -> Result<Vec<Remote>, String> {
        let path = format!("issues?state=all&labels={KNOWN_ISSUE}&per_page=100");
        self.list(&path)?
            .iter()
            .filter(|issue| issue.get("pull_request").is_none())
            .map(|issue| {
                let labels = issue["labels"].as_array().ok_or("an issue without labels")?;
                Ok(Remote {
                    number: number(issue)?,
                    title: text(issue, "title")?,
                    // An issue with no text has `null`.
                    body: issue["body"].as_str().unwrap_or_default().to_string(),
                    open: text(issue, "state")? == "open",
                    labels: labels.iter().map(|l| text(l, "name")).collect::<Result<_, _>>()?,
                })
            })
            .collect()
    }

    fn create_missing_labels(&self) -> Result<(), String> {
        let labels = self.list("labels?per_page=100")?;
        let existing: Vec<&str> = labels.iter().filter_map(|l| l["name"].as_str()).collect();
        for (name, color, description) in LABELS {
            if !existing.contains(&name) {
                let label = json!({ "name": name, "color": color, "description": description });
                self.write("POST", "labels", &label)?;
                println!("done: label {name}");
            }
        }
        Ok(())
    }

    /// Makes the change and gives the issue's number.
    fn apply(&self, change: &Change) -> Result<u64, String> {
        let Draft { title, body, labels } = &change.draft;
        let issue = match &change.action {
            Action::Create => {
                self.write("POST", "issues", &json!({ "title": title, "body": body, "labels": labels }))
            }
            Action::Update(number, _, labels) => self.write(
                "PATCH",
                &format!("issues/{number}"),
                &json!({ "title": title, "body": body, "labels": labels, "state": "open" }),
            ),
            Action::Close(number) => self.write(
                "PATCH",
                &format!("issues/{number}"),
                &json!({ "title": title, "body": body, "state": "closed", "state_reason": "completed" }),
            ),
        }?;
        number(&issue)
    }

    fn write(&self, method: &str, path: &str, body: &Value) -> Result<Value, String> {
        std::thread::sleep(PAUSE);
        let path = format!("repos/{{owner}}/{{repo}}/{path}");
        self.gh(&["api", "-X", method, &path, "--input", "-"], Some(body))
    }

    /// Every item of a list GitHub gives in pages.
    fn list(&self, path: &str) -> Result<Vec<Value>, String> {
        let path = format!("repos/{{owner}}/{{repo}}/{path}");
        let pages = self.gh(&["api", "--paginate", "--slurp", &path], None)?;
        let pages = pages.as_array().ok_or("gh gave no list of pages")?;
        Ok(pages.iter().filter_map(Value::as_array).flatten().cloned().collect())
    }

    fn gh(&self, args: &[&str], input: Option<&Value>) -> Result<Value, String> {
        let mut child = Command::new("gh")
            .current_dir(self.root)
            .args(args)
            .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("gh: {e}"))?;
        if let Some(input) = input {
            let mut stdin = child.stdin.take().expect("piped above");
            stdin.write_all(input.to_string().as_bytes()).map_err(|e| format!("gh: {e}"))?;
        }
        let output = child.wait_with_output().map_err(|e| format!("gh: {e}"))?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            return Err(format!("gh {}: {}", args.join(" "), error.trim()));
        }
        serde_json::from_slice(&output.stdout).map_err(|e| format!("gh {}: {e}", args.join(" ")))
    }
}

fn text(value: &Value, key: &str) -> Result<String, String> {
    value[key].as_str().map(str::to_string).ok_or(format!("gh's answer has no {key}"))
}

fn number(issue: &Value) -> Result<u64, String> {
    issue["number"].as_u64().ok_or("gh's answer has no issue number".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://github.com/o/r";

    const DOC: &str = "\
## Open
### KI-354 — Natively, `read_stdin` reads one line

**Severity:** High (a silent wrong answer) · **Area:** native

It reads one line,
see [KI-352](known_issues_resolved.md#ki-352).
### KI-036 — Small
**Severity:** Low · **Area:** VM
## Resolved
### KI-352 — Text is cut — FIXED 2026-12-26

Gone.
";

    fn known() -> KnownIssues {
        KnownIssues::parse(DOC)
    }

    /// The issue the sync would have made for `id`.
    fn made(id: &str, number: u64) -> Remote {
        let known = known();
        let draft = draft(known.get(id).unwrap(), &known, URL);
        Remote {
            number,
            title: draft.title,
            body: draft.body,
            open: true,
            labels: draft.labels.iter().map(|label| label.to_string()).collect(),
        }
    }

    fn actions(remotes: &[Remote]) -> Vec<(String, Action)> {
        let changes = plan(&known(), remotes, URL).expect("no problems");
        changes.into_iter().map(|change| (change.id, change.action)).collect()
    }

    #[test]
    fn an_open_ki_without_an_issue_gets_one() {
        let changes = plan(&known(), &[], URL).unwrap();
        let ids: Vec<&str> = changes.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["KI-036", "KI-354"], "the resolved one gets none");
        assert!(changes.iter().all(|c| c.action == Action::Create));
        let draft = &changes[1].draft;
        assert_eq!(draft.title, "KI-354: Natively, `read_stdin` reads one line");
        assert_eq!(draft.labels, [KNOWN_ISSUE, "severity: high", SILENT]);
        assert_eq!(changes[0].draft.labels, [KNOWN_ISSUE, "severity: low"]);
        assert_eq!(changes[0].draft.body, "**Severity:** Low · **Area:** VM");
    }

    #[test]
    fn issues_that_match_the_file_are_left_alone() {
        let mut planned = made("KI-036", 7);
        planned.labels.push("good first issue".to_string());
        planned.body = planned.body.replace('\n', "\r\n");
        assert_eq!(actions(&[planned, made("KI-354", 8)]), []);
    }

    #[test]
    fn an_issue_that_differs_is_updated_and_keeps_labels_the_sync_does_not_own() {
        let mut remote = made("KI-036", 7);
        remote.body = "Edited by hand.".to_string();
        remote.labels = vec!["severity: high".to_string(), "good first issue".to_string()];
        let labels = [KNOWN_ISSUE, "severity: low", "good first issue"].map(String::from).to_vec();
        assert_eq!(
            actions(&[remote, made("KI-354", 8)]),
            [("KI-036".to_string(), Action::Update(7, vec!["text", "labels"], labels))]
        );
    }

    #[test]
    fn a_closed_issue_of_an_open_ki_is_reopened() {
        let mut remote = made("KI-036", 7);
        remote.open = false;
        let actions = actions(&[remote, made("KI-354", 8)]);
        assert!(matches!(&actions[..], [(_, Action::Update(7, what, _))] if what == &["reopen"]));
    }

    #[test]
    fn a_resolved_ki_closes_its_issue_once() {
        let others = [made("KI-036", 7), made("KI-354", 8)];
        let mut remote = made("KI-352", 9);
        remote.title = "KI-352: Text is cut".to_string();
        let mut remotes = others.to_vec();
        remotes.push(remote);
        assert_eq!(actions(&remotes), [("KI-352".to_string(), Action::Close(9))]);
        remotes[2].open = false;
        assert_eq!(actions(&remotes), []);
    }

    #[test]
    fn nothing_is_planned_while_an_issue_or_an_entry_is_unclear() {
        let mut unknown = made("KI-036", 10);
        unknown.title = "KI-999: Gone".to_string();
        let mut unnamed = made("KI-036", 11);
        unnamed.title = "Like KI-036".to_string();
        let remotes = [made("KI-036", 7), made("KI-036", 8), unknown, unnamed];
        let problems = plan(&known(), &remotes, URL).unwrap_err();
        assert_eq!(problems.len(), 3, "{problems:?}");
        let known = KnownIssues::parse("## Open\n### KI-001 — No severity\n");
        assert_eq!(plan(&known, &[], URL).unwrap_err().len(), 1);
    }

    #[test]
    fn an_open_ki_needs_a_severity_and_a_resolved_one_does_not() {
        let known = KnownIssues::parse(
            "## Open\n### KI-001 — A\n\n**Severity:** Low · **Area:** VM\n### KI-002 — B\n\nText.\n## Resolved\n### KI-003 — C\n",
        );
        let problems = without_severity(&known);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("KI-002"), "{problems:?}");
    }

    #[test]
    fn a_paragraph_and_a_list_item_become_one_line() {
        let text =
            "One\ntwo\n\n- a\n  b\n- c\n\n1. d\n   e\n2. f\n\n| x |\n|---|\n| y |\nafter\nit";
        assert_eq!(
            unwrapped(text),
            "One two\n\n- a b\n- c\n\n1. d e\n2. f\n\n| x |\n|---|\n| y |\nafter it"
        );
    }

    #[test]
    fn code_keeps_its_lines_and_its_brackets() {
        let text = "Run\nit:\n```flux\nlet a = xs[0](1)\n  b\n```\nthen\nstop, `a[0](b)`.";
        let shown = "Run it:\n```flux\nlet a = xs[0](1)\n  b\n```\nthen stop, `a[0](b)`.";
        assert_eq!(full_links(&unwrapped(text), &known(), URL), shown);
    }

    #[test]
    fn links_lead_to_main_and_a_ki_to_its_heading() {
        let link = |target: &str| full_link(target, &known(), URL);
        let blob = "https://github.com/o/r/blob/main";
        assert_eq!(link("../src/lir/lower.rs"), format!("{blob}/src/lir/lower.rs"));
        assert_eq!(
            link("internals/parity.md#ways"),
            format!("{blob}/docs/internals/parity.md#ways")
        );
        assert_eq!(link("https://example.com/a#b"), "https://example.com/a#b");
        let resolved =
            format!("{blob}/docs/known_issues_resolved.md#ki-352--text-is-cut--fixed-2026-12-26");
        assert_eq!(link("#ki-352"), resolved, "it moved since the link was written");
        let open =
            format!("{blob}/docs/known_issues.md#ki-354--natively-read_stdin-reads-one-line");
        assert_eq!(link("known_issues.md#ki-354"), open);
        let text = full_links("a [`x`](../x.rs) and [y](#ki-352).", &known(), URL);
        assert_eq!(text, format!("a [`x`]({blob}/x.rs) and [y]({resolved})."));
    }
}
