use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use chrono::{DateTime, Utc};

use crate::launch::fleet::watch::git;
use crate::store::persistence::fleet::outcomes::SessionCommitRow;

const SHA_CHARS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub parent: String,
    pub tree: String,
    pub message: String,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owned {
    pub commit: Commit,
    pub session_id: i64,
    pub checkout: String,
}

fn committed_at(line: &str) -> Option<DateTime<Utc>> {
    let seconds = line.rsplit(' ').nth(1)?.parse().ok()?;
    DateTime::from_timestamp(seconds, 0)
}

fn commit_of(sha: &str, body: &str) -> Option<Commit> {
    let (head, message) = body.split_once("\n\n")?;
    let mut parents = Vec::new();
    let (mut tree, mut at) = (None, None);
    for line in head.lines() {
        match line.split_once(' ') {
            Some(("tree", id)) => tree = Some(id.to_owned()),
            Some(("parent", id)) => parents.push(id.to_owned()),
            Some(("committer", _)) => at = committed_at(line),
            _ => {}
        }
    }
    let [parent] = <[String; 1]>::try_from(parents).ok()?;
    Some(Commit {
        sha: sha.to_owned(),
        parent,
        tree: tree?,
        message: message.trim().to_owned(),
        at: at?,
    })
}

pub fn parsed(raw: &[u8]) -> Vec<Commit> {
    let mut found = Vec::new();
    let mut left = raw;
    while let Some(end) = left.iter().position(|byte| *byte == b'\n') {
        let head = String::from_utf8_lossy(&left[..end]).into_owned();
        left = &left[end + 1..];
        let fields: Vec<&str> = head.split(' ').collect();
        let [sha, "commit", size] = fields[..] else {
            continue;
        };
        let Some(body) = size.parse().ok().and_then(|size: usize| left.get(..size)) else {
            break;
        };
        found.extend(commit_of(sha, &String::from_utf8_lossy(body)));
        left = left.get(body.len() + 1..).unwrap_or_default();
    }
    found
}

fn is_sha(text: &str) -> bool {
    text.len() == SHA_CHARS && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub async fn read(rows: &[SessionCommitRow]) -> Vec<Owned> {
    let mut wanted: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for row in rows.iter().filter(|row| is_sha(&row.sha)) {
        wanted.entry(&row.checkout).or_default().insert(&row.sha);
    }
    let mut known: HashMap<String, Commit> = HashMap::new();
    for (checkout, shas) in wanted {
        let unread: Vec<&str> = shas
            .into_iter()
            .filter(|sha| !known.contains_key(*sha))
            .collect();
        if unread.is_empty() || !Path::new(checkout).is_dir() {
            continue;
        }
        let asked = unread.join("\n");
        let raw = git(checkout, &["cat-file", "--batch"], Some(asked.as_bytes())).await;
        let commits = parsed(&raw.unwrap_or_default());
        known.extend(commits.into_iter().map(|c| (c.sha.clone(), c)));
    }
    rows.iter()
        .filter_map(|row| {
            Some(Owned {
                commit: known.get(&row.sha)?.clone(),
                session_id: row.session_id,
                checkout: row.checkout.clone(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(sha: &str, parents: &[&str], message: &str) -> String {
        let parents: String = parents.iter().map(|p| format!("parent {p}\n")).collect();
        let body = format!(
            "tree t1\n{parents}author A <a@b.c> 90 +0200\ncommitter A <a@b.c> 100 +0200\n\n{message}\n"
        );
        format!("{sha} commit {}\n{body}\n", body.len())
    }

    #[test]
    fn a_batch_gives_each_commit_with_one_parent_and_passes_over_the_rest() {
        let raw = [
            object("aaa", &["p"], "One\n\nwith a body, and an é"),
            "bbb missing\n".to_owned(),
            object("ccc", &["p", "q"], "Merge"),
            object("ddd", &[], "Root"),
            object("eee", &["aaa"], "Two"),
        ]
        .concat();
        let found = parsed(raw.as_bytes());
        let shas: Vec<&str> = found.iter().map(|commit| commit.sha.as_str()).collect();
        assert_eq!(shas, ["aaa", "eee"]);
        assert_eq!(found[0].message, "One\n\nwith a body, and an é");
        assert_eq!(
            (found[0].tree.as_str(), found[0].parent.as_str()),
            ("t1", "p")
        );
        assert_eq!(found[0].at.timestamp(), 100);
    }

    #[test]
    fn a_batch_that_stops_halfway_gives_what_came_whole() {
        let whole = object("aaa", &["p"], "One");
        let cut = object("bbb", &["p"], "Two");
        let raw = format!("{whole}{}", &cut[..cut.len() - 5]);
        assert_eq!(parsed(raw.as_bytes()).len(), 1);
    }
}
