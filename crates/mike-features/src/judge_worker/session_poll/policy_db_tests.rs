use crate::actor_test_support::{SessionShape, seed_shaped_session};
use crate::session_state::SessionKind;
use crate::store::persistence::NeedsJudgmentQuery;
use crate::store::test_support::{TestDb, seed_project};

use super::cycle::judgeable_sessions;

fn query() -> NeedsJudgmentQuery<'static> {
    NeedsJudgmentQuery {
        judge_model: "test/session-judge",
        rubric_version: 1,
        settled_before: chrono::Utc::now() + chrono::Duration::minutes(1),
        limit: i64::MAX,
        max_attempts_per_day: 3,
    }
}

#[tokio::test]
async fn session_judge_skips_print_session() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire_shared().await?;
    let persist = db.persist().await?;
    let project = seed_project(
        persist.pool(),
        &format!("session-judge-print-{}", uuid::Uuid::new_v4()),
    )
    .await?;
    let person = seed_shaped_session(
        persist.pool(),
        project,
        SessionShape::live(SessionKind::Interactive),
    )
    .await?;
    let print = seed_shaped_session(
        persist.pool(),
        project,
        SessionShape::live(SessionKind::Print),
    )
    .await?;

    let picked: Vec<i64> = judgeable_sessions(&persist, &query())
        .await
        .iter()
        .map(|s| s.session_db_id)
        .collect();

    assert!(picked.contains(&person.id), "picked {picked:?}");
    assert!(!picked.contains(&print.id), "picked {picked:?}");
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn session_judge_skips_session_ended_past_window() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire_shared().await?;
    let persist = db.persist().await?;
    let project = seed_project(
        persist.pool(),
        &format!("session-judge-ended-{}", uuid::Uuid::new_v4()),
    )
    .await?;
    let live = seed_shaped_session(
        persist.pool(),
        project,
        SessionShape::live(SessionKind::Interactive),
    )
    .await?;
    let ended = seed_shaped_session(
        persist.pool(),
        project,
        SessionShape::ended_days_ago(SessionKind::Interactive, 3),
    )
    .await?;

    let picked: Vec<i64> = judgeable_sessions(&persist, &query())
        .await
        .iter()
        .map(|s| s.session_db_id)
        .collect();

    assert!(picked.contains(&live.id), "picked {picked:?}");
    assert!(!picked.contains(&ended.id), "picked {picked:?}");
    persist.pool().close().await;
    db.cleanup().await
}
