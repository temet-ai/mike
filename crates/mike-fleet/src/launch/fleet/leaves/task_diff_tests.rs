use chrono::{Duration, Utc};
use serde_json::json;

use super::*;

fn landed(id: i64, task: &str, sha: &str) -> FleetEvent {
    FleetEvent {
        id,
        run_id: "run".into(),
        task: Some(task.into()),
        session_uuid: None,
        kind: EventKind::CommitLanded,
        payload: json!({"sha": sha}),
        occurred_at: Utc::now() + Duration::seconds(id),
    }
}

#[test]
fn a_tasks_commits_are_its_own_oldest_first_with_the_reported_one_once() {
    let events = [
        landed(3, "T1", "ccc"),
        landed(1, "T1", "aaa"),
        landed(2, "T2", "bbb"),
    ];
    assert_eq!(commits_of(&events, "T1", "ccc"), ["aaa", "ccc"]);
    assert_eq!(commits_of(&events, "T1", "ddd"), ["aaa", "ccc", "ddd"]);
    assert_eq!(commits_of(&[], "T1", "ddd"), ["ddd"]);
}

#[test]
fn every_commit_keeps_its_own_part_of_a_long_excerpt() {
    let patches: Vec<String> = (0..6)
        .map(|n| format!("commit{n} {} end{n}", "x".repeat(9_000)))
        .collect();
    let shown = excerpt(&patches);
    for n in 0..6 {
        assert!(
            shown.contains(&format!("commit{n} ")) && shown.contains(&format!(" end{n}")),
            "commit {n} is missing from the excerpt"
        );
    }
    assert!(shown.chars().count() < EXCERPT_CHARS_IN_ALL + 6 * 40);
    let newest = shown.rsplit("commit5 ").next().unwrap_or_default();
    assert!(
        newest.chars().count() > EXCERPT_CHARS - 40,
        "the newest commit keeps its full room"
    );
}
