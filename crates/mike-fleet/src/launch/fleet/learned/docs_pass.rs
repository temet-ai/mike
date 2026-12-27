use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::LazyLock;

use chrono::{DateTime, Duration, Utc};
use regex::Regex;

use super::docs_facts::{self, CATEGORIES, Category, Change, QUESTION_SET as DOCS_QUESTION_SET};
use super::example::{Case, Found, ask_of, yes_or_no};
use crate::launch::fleet::watch::git;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const POINT: &str = "docs_agent";
pub const QUESTION_SET: &str = DOCS_QUESTION_SET;
pub const FOLLOWED: &str = "docs_pass_followed_v1";
pub const UNCHANGED: &str = "docs_contract_unchanged_v1";
const MAIN: &str = "origin/main";
const PASS_WITHIN: Duration = Duration::days(7);
const ITS_OWN: [&str; 2] = ["docs-agent@", "[docs-agent]"];
const LOG_FORMAT: &str = "--format=%x01%H%x02%ct%x02%ae%x02%s";

static ISSUE_NUMBER: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[a-z]+\((\d+)\)!?:").ok());

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landed {
    pub sha: String,
    pub at: DateTime<Utc>,
    pub issue: Option<String>,
    pub by_the_docs_agent: bool,
    pub changes: Vec<Change>,
}

fn landed(entry: &str) -> Option<Landed> {
    let (head, files) = entry.split_once('\n').unwrap_or((entry, ""));
    let mut fields = head.splitn(4, '\u{2}');
    let (sha, seconds) = (fields.next()?, fields.next()?);
    let (author, subject) = (fields.next()?, fields.next()?);
    let issue = ISSUE_NUMBER.as_ref()?.captures(subject);
    Some(Landed {
        sha: sha.to_owned(),
        at: DateTime::from_timestamp(seconds.parse().ok()?, 0)?,
        issue: issue.and_then(|found| Some(found.get(1)?.as_str().to_owned())),
        by_the_docs_agent: ITS_OWN
            .iter()
            .any(|mark| author.contains(mark) || subject.contains(mark)),
        changes: docs_facts::changes(files),
    })
}

pub fn parsed(log: &str) -> Vec<Landed> {
    log.split('\u{1}').filter_map(landed).collect()
}

fn is_document(path: &str) -> bool {
    path.starts_with("docs/") && path.ends_with(".md")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ruled<'a> {
    pub change: &'a Landed,
    pub category: &'static str,
    pub needed: bool,
    pub event: String,
    pub known_at: DateTime<Utc>,
}

fn first_edit<'a>(category: &Category, passes: &[&'a Landed]) -> Option<&'a Landed> {
    passes.iter().copied().find(|pass| {
        pass.changes
            .iter()
            .any(|one| category.documents.contains(&one.path.as_str()))
    })
}

fn ruled<'a>(
    change: &'a Landed,
    category: &Category,
    passes: &[&'a Landed],
    source: &str,
) -> Result<Ruled<'a>, &'static str> {
    let edit = first_edit(category, passes);
    let stands = category.contract_stands(&change.changes);
    let (needed, event, known_at) = match (edit, stands) {
        (Some(_), true) => return Err("open: the contract stands and its document was edited"),
        (None, false) => return Err("open: no edit of its documents, which alone proves nothing"),
        (Some(edit), false) if source == FOLLOWED => (true, "docs_pass", edit.at),
        (None, true) if source == UNCHANGED => (false, "contract", change.at),
        _ => return Err("settled by the other source"),
    };
    Ok(Ruled {
        change,
        category: category.name,
        needed,
        event: format!("{event}:{}", change.sha),
        known_at,
    })
}

pub fn read<'a>(commits: &'a [Landed], source: &str, found: &mut Found) -> Vec<Ruled<'a>> {
    let mut passes: BTreeMap<&str, Vec<&Landed>> = BTreeMap::new();
    for commit in commits.iter().filter(|c| !c.by_the_docs_agent) {
        let is_a_pass = commit.changes.iter().any(|one| is_document(&one.path));
        if let Some(issue) = commit.issue.as_deref().filter(|_| is_a_pass) {
            passes.entry(issue).or_default().push(commit);
        }
    }
    for of_issue in passes.values_mut() {
        of_issue.sort_by_key(|commit| commit.at);
    }
    let mut out = Vec::new();
    for change in commits {
        if change.changes.iter().any(|one| one.path.ends_with(".md")) {
            continue;
        }
        let issue = change.issue.as_deref().unwrap_or_default();
        let after: Vec<&Landed> = passes
            .get(issue)
            .into_iter()
            .flatten()
            .filter(|pass| pass.at > change.at && pass.at <= change.at + PASS_WITHIN)
            .copied()
            .collect();
        for category in CATEGORIES.iter().filter(|c| c.is_open(&change.changes)) {
            found.count("categories the changed files leave open");
            match ruled(change, category, &after, source) {
                Ok(one) => out.push(one),
                Err(why) => found.count(why),
            }
        }
    }
    out
}

fn group_of(change: &Landed) -> String {
    match &change.issue {
        Some(issue) => format!("issue:mike#{issue}"),
        None => format!("commit:{}", change.sha),
    }
}

fn case(ruled: &Ruled<'_>, facts: &docs_facts::Facts, session: Option<i64>) -> Option<Case> {
    let change = ruled.change;
    Some(Case {
        axis: ruled.category,
        item: format!("commit:{}/{}", change.sha, ruled.category),
        group: group_of(change),
        session_id: session,
        decided_at: change.at,
        known_at: ruled.known_at,
        features: docs_facts::numbers(ruled.category, &change.changes, &facts.lines)?,
        target: yes_or_no(ruled.needed),
        incumbent: None,
        ask: ask_of(&facts.state, &docs_facts::question(ruled.category)?),
        event: ruled.event.clone(),
    })
}

fn is_behind(commits: &[Landed], known: Option<DateTime<Utc>>) -> bool {
    commits.iter().map(|commit| commit.at).max() < known
}

async fn log(checkout: &str, since: DateTime<Utc>) -> Option<Vec<Landed>> {
    let since = format!("--since={}", since.to_rfc3339());
    let args = [
        "log",
        MAIN,
        "--no-merges",
        "--name-status",
        "--no-renames",
        &since,
        LOG_FORMAT,
    ];
    let raw = git(checkout, &args, None).await?;
    Some(parsed(&String::from_utf8_lossy(&raw)))
}

pub async fn find(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    source: &str,
) -> Result<Found, PersistError> {
    let elsewhere = || Found {
        read_here: Some(BTreeSet::new()),
        ..Found::default()
    };
    let checkouts = persist.fleet().checkouts_of_mike().await?;
    let Some(checkout) = checkouts.iter().find(|root| Path::new(root).is_dir()) else {
        return Ok(elsewhere());
    };
    let Some(commits) = log(checkout, since).await else {
        return Ok(elsewhere());
    };
    let known = persist.fleet().newest_learned(POINT, source).await?;
    if is_behind(&commits, known) {
        return Ok(elsewhere());
    }
    let mut found = Found::default();
    let rulings = read(&commits, source, &mut found);
    let shas: BTreeSet<&str> = rulings.iter().map(|one| one.change.sha.as_str()).collect();
    let shas: Vec<String> = shas.into_iter().map(str::to_owned).collect();
    let sessions: HashMap<String, i64> = persist
        .fleet()
        .sessions_of_commits(since, &shas)
        .await?
        .into_iter()
        .collect();
    let mut facts: HashMap<&str, docs_facts::Facts> = HashMap::new();
    for one in &rulings {
        let sha = one.change.sha.as_str();
        if !facts.contains_key(sha)
            && let Some(read) = docs_facts::read(checkout, sha, &one.change.changes).await
        {
            facts.insert(sha, read);
        }
        let case = facts
            .get(sha)
            .and_then(|facts| case(one, facts, sessions.get(sha).copied()));
        match case {
            Some(case) => found.settled(case),
            None => found.count("left out: the change could not be read"),
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;
    const CODE: &str = "crates/mike/src/a.rs";
    const TEST: &str = "crates/mike/src/a_tests.rs";

    fn commit(sha: &str, day: i64, subject: &str, files: &[&str]) -> String {
        let files: String = files.iter().map(|path| format!("M\t{path}\n")).collect();
        format!(
            "\u{1}{sha}\u{2}{}\u{2}a@b.c\u{2}{subject}\n\n{files}",
            day * DAY
        )
    }

    fn rulings(log: &[String], source: &str) -> Vec<(String, &'static str, bool)> {
        let commits = parsed(&log.concat());
        read(&commits, source, &mut Found::default())
            .into_iter()
            .map(|one| (one.change.sha.clone(), one.category, one.needed))
            .collect()
    }

    #[test]
    fn a_later_edit_of_its_document_shows_the_category_needed_one() {
        let log = [
            commit(
                "c1",
                1,
                "fix(7): the stream stops",
                &[CODE, "scripts/lib/b.sh"],
            ),
            commit(
                "d1",
                2,
                "docs(7): how a stream ends",
                &["docs/ARCHITECTURE.md"],
            ),
        ];
        let needed = [("c1".to_owned(), "architecture", true)];
        assert_eq!(rulings(&log, FOLLOWED), needed);
        assert!(rulings(&log, UNCHANGED).is_empty());
    }

    #[test]
    fn a_typo_fix_for_the_issue_rules_out_no_category() {
        let log = [
            commit(
                "c1",
                1,
                "fix(7): the stream stops",
                &[CODE, "scripts/lib/b.sh"],
            ),
            commit("d1", 2, "docs(7): a typo", &["docs/user-guide/streams.md"]),
            commit("d2", 30, "chore: nothing", &["README.md"]),
        ];
        for source in [FOLLOWED, UNCHANGED] {
            assert!(rulings(&log, source).is_empty(), "{source}");
        }
    }

    #[test]
    fn a_contract_that_provably_stands_needs_no_document() {
        let page = "frontend/src/routes/seats/+page.svelte";
        let log = [
            commit("c1", 1, "test(7): the stream", &[TEST]),
            commit("c2", 1, "fix: the page jumps", &[page]),
        ];
        assert_eq!(
            rulings(&log, UNCHANGED),
            [
                ("c1".to_owned(), "architecture", false),
                ("c2".to_owned(), "ui_help", false),
            ]
        );
        let mixed = [commit("c1", 1, "fix(7): the stream stops", &[TEST, CODE])];
        assert!(rulings(&mixed, UNCHANGED).is_empty());
    }

    #[test]
    fn a_document_edited_although_the_contract_stands_takes_the_label_back() {
        let change = commit("c1", 1, "test(7): the stream", &[TEST]);
        let edit = commit("d1", 3, "docs(7): the stream", &["docs/REQUEST_FLOW.md"]);
        let both = [change.clone(), edit];
        assert_eq!(rulings(&[change], UNCHANGED).len(), 1);
        for source in [FOLLOWED, UNCHANGED] {
            assert!(rulings(&both, source).is_empty(), "{source}");
        }
    }

    #[test]
    fn an_edit_for_another_issue_too_late_or_by_the_docs_agent_proves_nothing() {
        let change = commit("c1", 1, "fix(7): the stream stops", &[CODE]);
        for edit in [
            commit("d1", 2, "docs(8): ports", &["docs/ARCHITECTURE.md"]),
            commit(
                "d2",
                2,
                "docs(7): [docs-agent] update",
                &["docs/ARCHITECTURE.md"],
            ),
            commit("d3", 20, "docs(7): ports", &["docs/ARCHITECTURE.md"]),
        ] {
            assert!(
                rulings(&[change.clone(), edit.clone()], FOLLOWED).is_empty(),
                "{edit}"
            );
        }
    }

    #[test]
    fn a_clone_that_lacks_what_was_learned_stands_aside() {
        let commits = parsed(&commit("c1", 5, "fix(7): the stream stops", &[CODE]));
        let day = |day: i64| DateTime::from_timestamp(day * DAY, 0);
        assert!(is_behind(&commits, day(6)));
        assert!(!is_behind(&commits, day(5)));
        assert!(!is_behind(&commits, None));
        assert!(is_behind(&[], day(5)));
    }

    #[test]
    fn a_change_that_edits_documents_itself_is_left_out() {
        let log = [
            commit(
                "c1",
                1,
                "fix(7): the stream stops",
                &[CODE, "docs/SCHEMA.md"],
            ),
            commit("d1", 2, "docs(7): ports", &["docs/ARCHITECTURE.md"]),
        ];
        assert!(rulings(&log, FOLLOWED).is_empty());
    }
}
