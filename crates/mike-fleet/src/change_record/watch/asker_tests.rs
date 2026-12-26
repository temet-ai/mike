use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Duration as Span, Utc};

use super::*;
use crate::change_record::watch::author::Window;
use crate::change_record::watch::author_ref::Moved;
use crate::change_record::watch::record::{Changed, Marked};
use crate::store::persistence::change_record::author_questions::AuthorQuestion;

fn row(id: i64, path: &str, changed_at: DateTime<Utc>) -> AuthorQuestion {
    AuthorQuestion {
        change_event_id: id,
        checkout: "/w/a".to_owned(),
        kind: "shell_change".to_owned(),
        path: Some(path.to_owned()),
        before_sha: None,
        after_sha: None,
        branch: None,
        pushed: None,
        seat: None,
        candidates: Some(serde_json::json!([3, 7])),
        ref_home: Some("/w/b".to_owned()),
        folders: None,
        worktrees: None,
        owner: None,
        edits_from: changed_at - Span::seconds(32),
        shells_from: changed_at - Span::seconds(2),
        changed_at,
    }
}

fn shell(session: i64) -> ShellRun {
    ShellRun {
        session_id: session,
        tool_use_id: session * 10,
        started: DateTime::UNIX_EPOCH,
        finished: None,
        names_checkout: true,
        command: None,
        cwd: None,
    }
}

fn open(id: i64, path: &str, candidates: &[i64], runs: &Arc<Vec<ShellRun>>) -> Open {
    let at = Utc::now();
    Open {
        unnamed: Unnamed {
            id,
            change: Changed::File {
                path: path.to_owned(),
                before_sha: None,
                after_sha: None,
            },
            marked: None,
            owner: None,
        },
        who: Authorship::Unknown {
            candidates: candidates.to_vec(),
        },
        facts: AuthorFacts {
            candidates: candidates.to_vec(),
            path: path.to_owned(),
            calls: Vec::new(),
            runs: runs.clone(),
            changed: Window { from: at, to: at },
            ref_home: None,
            after_sha: None,
        },
    }
}

fn shape(groups: &[Group]) -> Vec<Vec<(&str, Vec<i64>)>> {
    groups
        .iter()
        .map(|group| {
            group
                .subjects
                .iter()
                .map(|subject| {
                    let ids = subject.changes.iter().map(|(change, _)| change.id);
                    (subject.facts.path.as_str(), ids.collect())
                })
                .collect()
        })
        .collect()
}

#[test]
fn groups_files_with_the_same_candidates_are_asked_about_together() {
    let runs = Arc::new(vec![shell(3), shell(7)]);
    let found = groups(vec![
        open(1, "a.rs", &[3, 7], &runs),
        open(2, "b.rs", &[3, 7, 9], &runs),
        open(3, "c.rs", &[3, 7], &runs),
    ]);
    assert_eq!(
        shape(&found),
        [
            vec![("a.rs", vec![1]), ("c.rs", vec![3])],
            vec![("b.rs", vec![2])]
        ]
    );
}

#[test]
fn groups_changes_seen_beside_other_commands_are_asked_about_apart() {
    let one = Arc::new(vec![shell(3), shell(7)]);
    let other = Arc::new(vec![shell(3)]);
    let found = groups(vec![
        open(1, "a.rs", &[3, 7], &one),
        open(2, "b.rs", &[3, 7], &other),
    ]);
    assert_eq!(found.len(), 2);
}

#[test]
fn groups_two_moves_with_the_same_facts_are_one_question() {
    let runs = Arc::new(vec![shell(3), shell(7)]);
    let found = groups(vec![
        open(1, "/w/a", &[3, 7], &runs),
        open(2, "/w/a", &[3, 7], &runs),
    ]);
    assert_eq!(shape(&found), [vec![("/w/a", vec![1, 2])]]);
}

#[test]
fn bursts_keep_each_changes_own_window_and_rebuild_ref_moves() {
    let now = Utc::now();
    let earlier = now - Span::hours(20);
    let mut push = row(4, "src/a.rs", earlier);
    push.kind = "push".to_owned();
    push.pushed = Some("7c50".to_owned());
    let found = bursts(&[
        row(1, "a.rs", earlier),
        row(2, "b.rs", now),
        row(3, "c.rs", earlier),
        push,
    ]);
    let ids: Vec<Vec<i64>> = found
        .iter()
        .map(|waiting| waiting.burst.changes.iter().map(|c| c.id).collect())
        .collect();
    assert_eq!(ids, [vec![1, 3, 4], vec![2]]);
    assert_eq!(found[0].burst.windows.changed_at, earlier);
    let push = &found[0].burst.changes[2];
    assert!(matches!(
        &push.change,
        Changed::Ref { moved: Moved::Remote { tip }, .. } if tip == "7c50"
    ));
    let marked = Marked {
        candidates: vec![3, 7],
        ref_home: Some("/w/b".to_owned()),
    };
    assert_eq!(push.marked, Some(marked));
}

#[test]
fn pause_doubles_while_the_model_is_silent_up_to_five_minutes() {
    assert_eq!(pause(0), Duration::from_secs(15));
    assert_eq!(pause(1), Duration::from_secs(30));
    assert_eq!(pause(4), Duration::from_secs(240));
    assert_eq!(pause(5), Duration::from_secs(300));
    assert_eq!(pause(400), Duration::from_secs(300));
}
