use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Utc};

use super::commit_message::features;
use super::commit_objects::{Commit, Owned, read as read_objects};
use super::composers::stored;
use super::example::{Case, Found, ask_of, fleet_group, yes_or_no};
use crate::launch::fleet::decisions::commit_message::{
    DESCRIBES, Landed, QUESTION_SET, UNMENTIONED, acted_on, questions, read_diff, shown_of, state,
};
use crate::launch::fleet::hunks::words;
use crate::store::persistence::fleet::outcomes::AskedMessageRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const REWORDED: &str = "commit_reworded_v1";
pub const SPLIT: &str = "commit_split_v1";
const REPLACED_BELOW: f64 = 1.0 / 3.0;
const KEPT_FROM: f64 = 2.0 / 3.0;
const NOT_NAMED_BELOW: f64 = 0.2;
const NAMED_FROM: f64 = 0.5;
const MOST_PARTS: usize = 8;
const TRAILERS: [&str; 4] = [
    "co-authored-by:",
    "signed-off-by:",
    "claude-session:",
    "reviewed-by:",
];

fn said(message: &str) -> BTreeSet<String> {
    let is_trailer = |line: &&str| {
        let line = line.trim_start().to_lowercase();
        TRAILERS.iter().any(|trailer| line.starts_with(trailer))
    };
    let own: Vec<&str> = message.lines().filter(|line| !is_trailer(line)).collect();
    words(&own.join("\n"))
}

fn subject(message: &str) -> BTreeSet<String> {
    words(message.lines().next().unwrap_or_default())
}

fn share_kept(of: &BTreeSet<String>, within: &BTreeSet<String>) -> Option<f64> {
    (!of.is_empty()).then(|| of.intersection(within).count() as f64 / of.len() as f64)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ruled<'a> {
    pub commit: &'a Owned,
    pub is_so: bool,
    pub event: String,
    pub known_at: DateTime<Utc>,
}

fn by_session(commits: &[Owned]) -> impl Iterator<Item = Vec<&Owned>> {
    let mut sessions: BTreeMap<i64, BTreeMap<&str, &Owned>> = BTreeMap::new();
    for owned in commits {
        sessions
            .entry(owned.session_id)
            .or_default()
            .entry(&owned.commit.sha)
            .or_insert(owned);
    }
    sessions
        .into_values()
        .map(|by_sha| by_sha.into_values().collect())
}

pub fn reworded(commits: &[Owned]) -> Vec<Ruled<'_>> {
    let mut found = Vec::new();
    for own in by_session(commits) {
        let mut same_change: BTreeMap<(&str, &str), Vec<&Owned>> = BTreeMap::new();
        for owned in own {
            let Commit { parent, tree, .. } = &owned.commit;
            same_change
                .entry((parent.as_str(), tree.as_str()))
                .or_default()
                .push(owned);
        }
        for mut versions in same_change.into_values() {
            versions.sort_by(|one, other| {
                let place = |owned: &Owned| (owned.commit.at, owned.commit.sha.clone());
                place(one).cmp(&place(other))
            });
            let Some(last) = versions.pop() else {
                continue;
            };
            versions.retain(|owned| said(&owned.commit.message) != said(&last.commit.message));
            if !versions.is_empty() {
                found.extend(against_the_last(&versions, last));
            }
        }
    }
    found
}

fn against_the_last<'a>(earlier: &[&'a Owned], last: &'a Owned) -> Vec<Ruled<'a>> {
    let finally = said(&last.commit.message);
    let ruled = |commit: &'a Owned, is_so: bool| Ruled {
        commit,
        is_so,
        event: format!("rewording:{}", commit.commit.sha),
        known_at: last.commit.at,
    };
    let mut found: Vec<Ruled<'a>> = earlier
        .iter()
        .filter_map(|&owned| {
            let kept = share_kept(&subject(&owned.commit.message), &finally)?;
            if kept < REPLACED_BELOW {
                Some(ruled(owned, false))
            } else {
                (kept >= KEPT_FROM).then(|| ruled(owned, true))
            }
        })
        .collect();
    found.push(ruled(last, true));
    found
}

fn parts_of<'a>(whole: &Commit, children: &BTreeMap<&str, Vec<&'a Owned>>) -> Vec<&'a Owned> {
    let mut paths: Vec<Vec<&Owned>> = children
        .get(whole.parent.as_str())
        .into_iter()
        .flatten()
        .filter(|owned| owned.commit.sha != whole.sha && owned.commit.tree != whole.tree)
        .map(|owned| vec![*owned])
        .collect();
    while let Some(path) = paths.pop() {
        let Some(tip) = path.last().filter(|_| path.len() < MOST_PARTS) else {
            continue;
        };
        for next in children.get(tip.commit.sha.as_str()).into_iter().flatten() {
            let mut longer = path.clone();
            longer.push(*next);
            if next.commit.tree == whole.tree {
                return longer;
            }
            paths.push(longer);
        }
    }
    Vec::new()
}

pub fn split(commits: &[Owned]) -> Vec<Ruled<'_>> {
    let mut found = Vec::new();
    for own in by_session(commits) {
        let mut children: BTreeMap<&str, Vec<&Owned>> = BTreeMap::new();
        for &owned in &own {
            children
                .entry(&owned.commit.parent)
                .or_default()
                .push(owned);
        }
        for whole in own {
            let parts = parts_of(&whole.commit, &children);
            found.extend(against_its_parts(whole, &parts));
        }
    }
    found
}

fn against_its_parts<'a>(whole: &'a Owned, parts: &[&Owned]) -> Option<Ruled<'a>> {
    let message = said(&whole.commit.message);
    let named: Vec<f64> = parts
        .iter()
        .map(|part| share_kept(&subject(&part.commit.message), &message))
        .collect::<Option<_>>()?;
    let least = named.into_iter().reduce(f64::min)?;
    let is_so = if least < NOT_NAMED_BELOW {
        true
    } else if least >= NAMED_FROM {
        false
    } else {
        return None;
    };
    let last = parts.iter().map(|part| part.commit.at).max()?;
    Some(Ruled {
        commit: whole,
        is_so,
        event: format!("parts:{}", whole.commit.sha),
        known_at: last.max(whole.commit.at),
    })
}

async fn facts_of(
    owned: &Owned,
    asked: Option<&AskedMessageRow>,
) -> Option<(serde_json::Value, String)> {
    if let Some(asked) = asked.filter(|asked| !asked.run_id.is_empty()) {
        return Some((asked.state.clone(), fleet_group(&asked.run_id)));
    }
    let landed = Landed {
        repo: &owned.checkout,
        sha: &owned.commit.sha,
        message: &owned.commit.message,
        seat: "",
        session_db_id: Some(owned.session_id),
        fleet_id: None,
        task: None,
    };
    let diff = read_diff(&landed).await?;
    Some((
        state(&landed, &diff),
        format!("session:{}", owned.session_id),
    ))
}

async fn case(
    axis: &'static str,
    ruled: Ruled<'_>,
    asked: Option<&AskedMessageRow>,
) -> Option<Case> {
    let owned = ruled.commit;
    let (state, group) = facts_of(owned, asked).await?;
    let answers = asked.and_then(|asked| asked.answers.as_ref());
    Some(Case {
        axis,
        item: format!("commit:{}", owned.commit.sha),
        group,
        session_id: Some(owned.session_id),
        decided_at: owned.commit.at,
        known_at: ruled.known_at,
        features: features(&state),
        target: yes_or_no(ruled.is_so),
        incumbent: answers
            .and_then(|answers| acted_on(&stored(answers), axis, shown_of(&state)))
            .map(yes_or_no),
        ask: ask_of(&state, &questions()),
        event: ruled.event,
    })
}

pub async fn find(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    source: &str,
) -> Result<Found, PersistError> {
    let rows = persist.fleet().commits_of_sessions_since(since).await?;
    let commits = read_objects(&rows).await;
    let (axis, ruled) = if source == REWORDED {
        (DESCRIBES, reworded(&commits))
    } else {
        (UNMENTIONED, split(&commits))
    };
    let shas: Vec<String> = ruled.iter().map(|r| r.commit.commit.sha.clone()).collect();
    let asked: HashMap<String, AskedMessageRow> = persist
        .fleet()
        .commit_messages_asked(&shas, QUESTION_SET)
        .await?
        .into_iter()
        .map(|row| (row.sha.clone(), row))
        .collect();
    let mut found = Found {
        read_here: Some(
            commits
                .iter()
                .map(|owned| format!("commit:{}", owned.commit.sha))
                .collect(),
        ),
        ..Found::default()
    };
    for one in ruled {
        let asked = asked.get(&one.commit.commit.sha);
        match case(axis, one, asked).await {
            Some(case) => found.settled(case),
            None => found.count("left out: the change could not be read"),
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(sha: &str, (parent, tree): (&str, &str), at: i64, message: &str) -> Owned {
        Owned {
            commit: Commit {
                sha: sha.into(),
                parent: parent.into(),
                tree: tree.into(),
                message: message.into(),
                at: DateTime::from_timestamp(at, 0).unwrap_or_default(),
            },
            session_id: 1,
            checkout: "/srv/app".into(),
        }
    }

    fn shas<'a>(found: &'a [Ruled<'_>]) -> Vec<(&'a str, bool)> {
        found
            .iter()
            .map(|one| (one.commit.commit.sha.as_str(), one.is_so))
            .collect()
    }

    #[test]
    fn a_message_replaced_for_the_same_change_did_not_describe_it() {
        let commits = [
            owned("a", ("p", "t"), 10, "work in progress"),
            owned("b", ("p", "t"), 20, "The parser reads quoted commas"),
        ];
        let found = reworded(&commits);
        assert_eq!(shas(&found), [("a", false), ("b", true)]);
        assert_eq!(found[0].known_at.timestamp(), 20);
        assert_eq!(found[0].event, "rewording:a");
    }

    #[test]
    fn a_later_rewording_corrects_the_label_under_the_same_event() {
        let first = [
            owned("a", ("p", "t"), 10, "work in progress"),
            owned("b", ("p", "t"), 20, "The parser reads quoted commas"),
        ];
        let then = [
            first.as_slice(),
            &[owned("c", ("p", "t"), 30, "Exports hold every column")],
        ]
        .concat();
        let of_b = |found: &[Ruled<'_>]| {
            found
                .iter()
                .find(|one| one.commit.commit.sha == "b")
                .map(|one| (one.is_so, one.event.clone()))
        };
        assert_eq!(of_b(&reworded(&first)), Some((true, "rewording:b".into())));
        assert_eq!(of_b(&reworded(&then)), Some((false, "rewording:b".into())));
    }

    #[test]
    fn a_new_trailer_or_another_change_is_no_rewording() {
        let trailer = [
            owned("a", ("p", "t"), 10, "The parser reads commas"),
            owned(
                "b",
                ("p", "t"),
                20,
                "The parser reads commas\n\nSigned-off-by: A",
            ),
        ];
        assert!(reworded(&trailer).is_empty());
        let other_tree = [
            owned("a", ("p", "t"), 10, "work in progress"),
            owned("b", ("p", "u"), 20, "The parser reads quoted commas"),
        ];
        assert!(reworded(&other_tree).is_empty());
    }

    #[test]
    fn a_commit_made_again_in_parts_is_compared_with_what_the_parts_say() {
        let parts = [
            owned("b", ("p", "u"), 20, "The parser reads quoted commas"),
            owned("c", ("b", "t"), 30, "Drop the unused export button"),
        ];
        let silent = owned("a", ("p", "t"), 10, "The parser reads quoted commas");
        let whole = [std::slice::from_ref(&silent), &parts].concat();
        assert_eq!(shas(&split(&whole)), [("a", true)]);
        let named = owned(
            "a",
            ("p", "t"),
            10,
            "The parser reads quoted commas\n\nIt also drops the unused export button.",
        );
        let whole = [std::slice::from_ref(&named), &parts].concat();
        assert_eq!(shas(&split(&whole)), [("a", false)]);
    }

    #[test]
    fn parts_that_end_in_other_files_or_belong_to_another_session_prove_nothing() {
        let elsewhere = [
            owned("a", ("p", "t"), 10, "The parser reads quoted commas"),
            owned("b", ("p", "u"), 20, "The parser reads quoted commas"),
            owned("c", ("b", "v"), 30, "Drop the unused export button"),
        ];
        assert!(split(&elsewhere).is_empty());
        let mut theirs = elsewhere;
        theirs[2].commit.tree = "t".into();
        theirs[2].session_id = 2;
        assert!(split(&theirs).is_empty());
    }
}
