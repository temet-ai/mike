use std::sync::Arc;
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Utc};
use mike_base::code_notes::CodeNotes;
use serde_json::json;
use uuid::Uuid;

use super::code_scan::{finding, scan_of};
use super::fixture;
use super::seed::{CHECKOUT, event, project, session};
use crate::change_record::ChangeKind;
use crate::change_record::code_scan::Poster;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::change_record::author_questions::NewAuthorQuestion;
use crate::store::persistence::fleet_repo::FleetPersist as _;

async fn waiting_change_with_a_finding(
    handle: &PersistHandle,
    at: DateTime<Utc>,
) -> anyhow::Result<(i64, i64)> {
    let project_id = project(handle.pool()).await?;
    let mut change = event(project_id, ChangeKind::ShellChange, &["src/a.rs"]);
    change.at = at;
    change.detail = json!({"author": "pending"});
    let ids = handle.fleet().insert_change_events(&[change]).await?;
    let machine = handle
        .host_machine()
        .ok_or_else(|| anyhow::anyhow!("no host machine"))?;
    handle
        .fleet()
        .mark_change_unanswered(&NewAuthorQuestion {
            change_event_id: ids[0],
            kind: ChangeKind::ShellChange,
            detail: &json!({"author": "unanswered", "candidates": [1, 2]}),
            machine,
            edits_from: at,
            shells_from: at,
            changed_at: at,
            ref_home: None,
            ask_after: at,
        })
        .await?;
    let scan = scan_of(ids[0], &["fp-a"], vec![finding("r", "fp-a")]);
    handle.fleet().record_code_scan(&scan).await?;
    sqlx::query("UPDATE workspace.code_findings SET found_at = $1")
        .bind(at)
        .execute(handle.pool())
        .await?;
    Ok((ids[0], project_id))
}

fn told(notes: &CodeNotes, session: Uuid) -> Vec<String> {
    notes
        .take_settled(session, StdDuration::ZERO, StdDuration::ZERO)
        .into_iter()
        .map(|note| note.rule_id)
        .collect()
}

#[tokio::test]
async fn a_finding_is_told_once_its_author_is_known_hours_after_it_was_found() -> anyhow::Result<()>
{
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let now = Utc::now();
    let found_at = now - Duration::hours(20);
    let (change, project_id) = waiting_change_with_a_finding(&f.handle, found_at).await?;
    let author = session(f.handle.pool(), project_id, None).await?;
    let uuid: Uuid = sqlx::query_scalar("SELECT session_uuid FROM sessions.sessions WHERE id = $1")
        .bind(author)
        .fetch_one(f.handle.pool())
        .await?;
    let notes = Arc::new(CodeNotes::default());
    let mut poster = Poster::new(notes.clone());
    let roots = [CHECKOUT.to_owned()];
    poster.post(&f.handle, &roots).await;
    poster.post_named_late(&f.handle, &roots, now).await;
    assert!(told(&notes, uuid).is_empty(), "nobody is known yet");

    let named = json!({"author": "jev", "percent": 90});
    f.handle
        .fleet()
        .settle_change_author(change, Some(author), ChangeKind::ShellChange, &named, now)
        .await?;
    poster.post(&f.handle, &roots).await;
    let elsewhere = ["/work/beta".to_owned()];
    poster.post_named_late(&f.handle, &elsewhere, now).await;
    assert!(told(&notes, uuid).is_empty(), "nobody works there now");
    poster.post_named_late(&f.handle, &roots, now).await;
    assert_eq!(told(&notes, uuid), ["r"]);
    poster.post_named_late(&f.handle, &roots, now).await;
    assert!(told(&notes, uuid).is_empty(), "told once");

    let notes = Arc::new(CodeNotes::default());
    let mut restarted = Poster::new(notes.clone());
    restarted.post_named_late(&f.handle, &roots, now).await;
    assert_eq!(told(&notes, uuid), ["r"], "not told before the restart");

    sqlx::query("UPDATE sessions.sessions SET ended_at = now() WHERE id = $1")
        .bind(author)
        .execute(f.handle.pool())
        .await?;
    let notes = Arc::new(CodeNotes::default());
    let mut after_the_end = Poster::new(notes.clone());
    after_the_end.post_named_late(&f.handle, &roots, now).await;
    assert!(told(&notes, uuid).is_empty(), "the session has ended");
    f.db.cleanup().await
}

async fn detail_of(handle: &PersistHandle, change: i64) -> anyhow::Result<serde_json::Value> {
    Ok(
        sqlx::query_scalar("SELECT detail FROM workspace.change_events WHERE id = $1")
            .bind(change)
            .fetch_one(handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn a_question_nobody_answered_in_three_days_ends_as_unknown() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let now = Utc::now();
    let found_at = now - Duration::hours(71);
    let (change, _) = waiting_change_with_a_finding(&f.handle, found_at).await?;
    let machine = f.handle.host_machine().unwrap_or_default();
    let fleet = f.handle.fleet();
    assert_eq!(fleet.changes_to_ask_about(machine, now).await?.len(), 1);
    assert_eq!(fleet.forget_author_questions(machine, now).await?, 0);

    let later = now + Duration::hours(2);
    assert!(fleet.changes_to_ask_about(machine, later).await?.is_empty());
    assert_eq!(fleet.forget_author_questions(machine, later).await?, 1);
    let ended = json!({"author": "unknown", "candidates": [1, 2]});
    assert_eq!(detail_of(&f.handle, change).await?, ended);
    f.db.cleanup().await
}

#[tokio::test]
async fn a_settled_change_keeps_its_first_author_and_drops_its_candidates() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let now = Utc::now();
    let (change, project_id) = waiting_change_with_a_finding(&f.handle, now).await?;
    let author = session(f.handle.pool(), project_id, None).await?;
    let named = json!({"author": "jev", "percent": 90});
    let fleet = f.handle.fleet();
    fleet
        .settle_change_author(change, Some(author), ChangeKind::ShellChange, &named, now)
        .await?;
    let nobody = json!({"author": "unknown", "candidates": [1, 2]});
    fleet
        .settle_change_author(change, None, ChangeKind::ShellChange, &nobody, now)
        .await?;
    let machine = f.handle.host_machine().unwrap_or_default();
    let later = now + Duration::hours(80);
    assert_eq!(fleet.forget_author_questions(machine, later).await?, 0);
    assert_eq!(detail_of(&f.handle, change).await?, named);
    f.db.cleanup().await
}
