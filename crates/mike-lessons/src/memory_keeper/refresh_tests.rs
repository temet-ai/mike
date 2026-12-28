use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::*;
use crate::lesson_cache::keeper::GoalEnd;

fn row(project_id: i64, slug: &str) -> OpenCardRow {
    OpenCardRow {
        thread_id: project_id * 100,
        project_id,
        slug: slug.to_owned(),
        title: format!("{slug} title"),
        goal: String::new(),
        status: "implementing".to_owned(),
        branch: None,
        worktree: None,
        last_session_uuid: None,
        last_checkpoint_at: DateTime::<Utc>::UNIX_EPOCH,
        text: format!("card {slug}"),
        content_hash: format!("hash-{slug}"),
        stale_text: None,
        state_at: None,
        linked_sessions: vec![Uuid::from_u128(1), Uuid::from_u128(1)],
        checkout_dirs: vec!["/work/app".to_owned()],
        latest_ord: Some(7),
        writer_sessions: vec![Uuid::from_u128(1), Uuid::from_u128(2)],
        writer_ords: vec![7, 3],
        unattributed_ord: Some(1),
    }
}

#[test]
fn build_rows_group_by_project_id() {
    let snapshot = build(
        4,
        vec![row(1, "alpha"), row(1, "beta"), row(2, "gamma")],
        Vec::new(),
    );
    assert_eq!(snapshot.generation, 4);
    assert!(snapshot.loaded);
    let app = snapshot.projects.get(&1);
    assert_eq!(app.map(|p| p.threads.len()), Some(2));
    let gamma = snapshot.projects.get(&2).and_then(|p| p.entry("gamma"));
    assert_eq!(gamma.map(|e| e.thread_id), Some(200));
    assert_eq!(gamma.map(|e| e.text.as_ref()), Some("card gamma"));
}

#[test]
fn build_linked_sessions_are_deduplicated() {
    let snapshot = build(1, vec![row(1, "alpha")], Vec::new());
    let entry = snapshot.projects.get(&1).and_then(|p| p.entry("alpha"));
    assert_eq!(entry.map(|e| e.facts.linked_sessions.len()), Some(1));
}

#[test]
fn build_writer_ords_pair_each_session_with_its_newest_entry() {
    let snapshot = build(1, vec![row(1, "alpha")], Vec::new());
    let entry = snapshot.projects.get(&1).and_then(|p| p.entry("alpha"));
    let log = entry.map(|e| e.log.clone()).unwrap_or_default();
    assert_eq!(log.latest_ord, Some(7));
    assert_eq!(log.writer_ords.get(&Uuid::from_u128(2)), Some(&3));
    assert_eq!(log.others_newest(Uuid::from_u128(1)), Some(3));
}

#[test]
fn build_goal_that_names_an_end_keeps_that_end() {
    let mut ending = row(1, "alpha");
    ending.goal = "Until 2 January 08:00 UTC no tower waits".to_owned();
    let snapshot = build(1, vec![ending, row(1, "beta")], Vec::new());
    let end = |slug: &str| {
        let entry = snapshot.projects.get(&1).and_then(|p| p.entry(slug));
        entry.and_then(|e| e.facts.goal_ends_at)
    };
    let moment = DateTime::<Utc>::UNIX_EPOCH + chrono::Duration::hours(32);
    assert_eq!(
        end("alpha"),
        Some(GoalEnd {
            earliest: moment,
            latest: moment,
        })
    );
    assert_eq!(end("beta"), None);
}
