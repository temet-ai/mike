use chrono::{SubsecRound, Utc};
use serde_json::json;
use uuid::Uuid;

use super::*;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::Fixture;

const PARENT: &str = "dd3d7e74-3e7e-41b3-92da-53421f72135a";

#[test]
fn forked_from_reads_the_resumed_session_of_a_fork() {
    let parent = PARENT.parse().ok();
    let own = "4207becb-c323-4295-8422-1833d0feb2f5";
    let split = json!(["--resume", PARENT, "--fork-session", "--session-id", own]);
    let joined = json!(["--fork-session", format!("--resume={PARENT}")]);
    assert_eq!(forked_from(&split), parent);
    assert_eq!(forked_from(&joined), parent);
}

#[test]
fn forked_from_is_none_for_a_launch_that_copies_nothing() {
    for args in [
        json!(["--model", "opus"]),
        json!(["--resume", PARENT]),
        json!(["--fork-session"]),
        json!(["--resume", "by-name", "--fork-session"]),
        json!({}),
    ] {
        assert_eq!(forked_from(&args), None, "{args}");
    }
}

async fn launch(f: &Fixture, args: Value, at: DateTime<Utc>) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO launch.launches (session_uuid, backend, folder, claude_args, created_at)
         VALUES ($1, 'none', '/srv/project', $2, $3)",
    )
    .bind(f.session)
    .bind(args)
    .bind(at)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn copied_from_reads_the_first_launch_of_the_session() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    assert_eq!(f.handle.lessons().copied_from(f.session).await?, None);
    let at = Utc::now().trunc_subsecs(6);
    let own = f.session.to_string();
    launch(&f, json!(["--resume", PARENT, "--fork-session"]), at).await?;
    let later = at + chrono::Duration::hours(1);
    launch(&f, json!(["--resume", own, "--fork-session"]), later).await?;
    let copy = f.handle.lessons().copied_from(f.session).await?;
    let parent = PARENT.parse()?;
    assert_eq!(copy, Some(CopiedFrom { parent, at }));
    Ok(())
}

#[tokio::test]
async fn copied_from_reads_a_fork_the_client_reported_and_no_resume() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let parent = Uuid::new_v4();
    sqlx::query(
        "WITH parent AS (
             INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
             SELECT $2, project_id, now(), now() FROM sessions.sessions WHERE session_uuid = $1
             RETURNING id)
         UPDATE sessions.sessions s SET parent_session_id = parent.id, parent_via = 'fork'
           FROM parent WHERE s.session_uuid = $1",
    )
    .bind(f.session)
    .bind(parent)
    .execute(f.handle.pool())
    .await?;
    let copy = f.handle.lessons().copied_from(f.session).await?;
    assert_eq!(copy.map(|copy| copy.parent), Some(parent));
    sqlx::query("UPDATE sessions.sessions SET parent_via = 'resume' WHERE session_uuid = $1")
        .bind(f.session)
        .execute(f.handle.pool())
        .await?;
    assert_eq!(f.handle.lessons().copied_from(f.session).await?, None);
    Ok(())
}
