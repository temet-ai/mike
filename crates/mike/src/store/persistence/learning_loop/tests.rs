use chrono::{Duration, Utc};

use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;
use crate::store::persistence::web_repo::WebPersist as _;

async fn stored_run(handle: &PersistHandle, kind: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.consolidation_runs
                 (run_kind_id, trigger_id, status_id, finished_at)
         SELECT k.id, t.id, s.id, now()
           FROM memory.consolidation_run_kinds k, memory.consolidation_triggers t,
                memory.consolidation_run_statuses s
          WHERE k.code = $1 AND t.code = 'schedule' AND s.code = 'completed'
         RETURNING id",
    )
    .bind(kind)
    .fetch_one(handle.pool())
    .await?)
}

#[tokio::test]
async fn a_cleanup_that_removed_nothing_is_no_consolidation() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let since = Utc::now() - Duration::days(1);
    let cleanup = stored_run(&handle, "gc").await?;
    let empty = handle.web().learning_loop_counts(since).await?;
    assert_eq!(empty.consolidation_runs, 0);
    assert_eq!(empty.consolidation_runs_at, None);

    stored_run(&handle, "nightly").await?;
    let nightly = handle.web().learning_loop_counts(since).await?;
    assert_eq!(nightly.consolidation_runs, 1);
    assert!(nightly.consolidation_runs_at.is_some());

    sqlx::query(
        "INSERT INTO memory.consolidation_actions
                (run_id, lesson_uuid, action_kind_id, outcome_id, lesson_text)
         SELECT $1, gen_random_uuid(), k.id, o.id, 'an expired lesson'
           FROM memory.consolidation_action_kinds k, memory.consolidation_outcomes o
          WHERE k.code = 'deleted_expired' AND o.code = 'applied'",
    )
    .bind(cleanup)
    .execute(handle.pool())
    .await?;
    let removed = handle.web().learning_loop_counts(since).await?;
    assert_eq!(removed.consolidation_runs, 2);
    db.cleanup().await?;
    Ok(())
}
