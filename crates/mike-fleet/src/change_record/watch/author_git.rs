use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};

use super::author::Authorship;
use super::author_ref::{self, Pick};
use super::git::{Git, GitError};
use super::record::{Burst, Changed};
use crate::change_record::placed::Placed;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const LOOK_BACK_MINUTES: i64 = 15;
const ENTRIES: &str = "-n60";
const CLOCK_SECONDS: i64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub commit: String,
    pub at: DateTime<Utc>,
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brought {
    pub commit: String,
    pub at: DateTime<Utc>,
    pub files: BTreeMap<String, Option<String>>,
    pub who: Authorship,
}

pub fn parse_reflog(raw: &str) -> Vec<Entry> {
    raw.lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\0');
            let commit = fields.next()?.to_owned();
            let selector = fields.next()?;
            let seconds = selector.split_once("@{")?.1.strip_suffix('}')?;
            Some(Entry {
                commit,
                at: DateTime::from_timestamp(seconds.parse().ok()?, 0)?,
                action: fields.next()?.to_owned(),
            })
        })
        .collect()
}

pub fn writes_files(action: &str) -> bool {
    !action.starts_with("commit") && !action.starts_with("Branch:")
}

pub fn recent(entries: &[Entry], changed_at: DateTime<Utc>) -> Vec<(&Entry, &Entry)> {
    let from = changed_at - Duration::minutes(LOOK_BACK_MINUTES);
    let to = changed_at + Duration::seconds(CLOCK_SECONDS);
    entries
        .iter()
        .zip(entries.iter().skip(1))
        .filter(|(entry, _)| entry.at >= from && entry.at <= to && writes_files(&entry.action))
        .collect()
}

pub fn parse_tree_changes(raw: &str) -> BTreeMap<String, Option<String>> {
    let fields: Vec<&str> = raw.split('\0').collect();
    fields
        .as_chunks::<2>()
        .0
        .iter()
        .filter_map(|[change, path]| {
            let sha = change.split(' ').nth(3)?;
            let gone = sha.bytes().all(|byte| byte == b'0');
            Some(((*path).to_owned(), (!gone).then(|| sha.to_owned())))
        })
        .collect()
}

pub fn found<'a>(brought: &'a [Brought], path: &str, after: Option<&str>) -> Option<&'a Brought> {
    brought.iter().find(|one| {
        one.files
            .get(path)
            .is_some_and(|sha| sha.as_deref() == after)
    })
}

fn changes_a_file_of(files: &BTreeMap<String, Option<String>>, burst: &Burst) -> bool {
    burst.changes.iter().any(|unnamed| {
        matches!(&unnamed.change, Changed::File { path, after_sha, .. }
            if files.get(path).is_some_and(|sha| sha == after_sha))
    })
}

async fn entries_of(git: &Git, burst: &Burst) -> Result<Vec<Entry>, GitError> {
    if !burst
        .changes
        .iter()
        .any(|unnamed| matches!(unnamed.change, Changed::File { .. }))
    {
        return Ok(Vec::new());
    }
    let raw = git
        .run(&[
            "log",
            "-g",
            "--date=unix",
            "--format=%H%x00%gd%x00%gs",
            ENTRIES,
        ])
        .await?;
    Ok(parse_reflog(&String::from_utf8_lossy(&raw)))
}

async fn files_between(
    git: &Git,
    old: &str,
    new: &str,
) -> Result<BTreeMap<String, Option<String>>, GitError> {
    let raw = git
        .run(&["diff-tree", "-r", "--no-renames", "-z", old, new])
        .await?;
    Ok(parse_tree_changes(&String::from_utf8_lossy(&raw)))
}

async fn who_moved(
    persist: &PersistHandle,
    git: &Git,
    entry: &Entry,
    placed: &Placed,
) -> Result<Authorship, PersistError> {
    let until = entry.at + Duration::seconds(CLOCK_SECONDS);
    let runs = persist
        .fleet()
        .shell_commands_running(git.root(), entry.at, until, placed)
        .await?;
    let worktrees = author_ref::worktrees(git).await.unwrap_or_default();
    Ok(
        match author_ref::pick_mover(&runs, git.root(), &worktrees) {
            Pick::Ran(who) => who,
            Pick::Tied(candidates) => Authorship::Unknown { candidates },
            Pick::NoGit => Authorship::Unknown {
                candidates: Vec::new(),
            },
        },
    )
}

async fn known_entries(git: &Git, burst: &Burst) -> Vec<Entry> {
    entries_of(git, burst).await.unwrap_or_else(|err| {
        tracing::debug!(root = %git.root(), error = %err, "change record: this checkout has no reflog to read");
        Vec::new()
    })
}

async fn files_of_move(
    git: &Git,
    old: &str,
    new: &str,
) -> Option<BTreeMap<String, Option<String>>> {
    files_between(git, old, new)
        .await
        .inspect_err(|err| {
            tracing::warn!(root = %git.root(), error = %err, "change record: the files of a git move could not be read");
        })
        .ok()
}

pub async fn brought_in(
    persist: &PersistHandle,
    git: &Git,
    burst: &Burst,
) -> Result<Vec<Brought>, PersistError> {
    let entries = known_entries(git, burst).await;
    let mut all = Vec::new();
    for (entry, before) in recent(&entries, burst.windows.changed_at) {
        let files = files_of_move(git, &before.commit, &entry.commit).await;
        let Some(files) = files.filter(|files| changes_a_file_of(files, burst)) else {
            continue;
        };
        let who = who_moved(persist, git, entry, &burst.placed).await?;
        all.push(Brought {
            commit: entry.commit.clone(),
            at: entry.at,
            files,
            who,
        });
    }
    Ok(all)
}

#[cfg(test)]
#[path = "author_git_tests.rs"]
mod tests;
