use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::CrossSessionSnapshot;
use crate::change_feed::{ChangeFeed, spawn_change_feed_for_tests};
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

async fn calibrated_rollup(persist: &PersistHandle, day_offset: i32) -> anyhow::Result<i64> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO eval.rollups (for_day, sql_version, mode, labels_as_of, finished_at)
         VALUES (current_date - $1::int, 'jc18-v1', 'manual', now(), now() - interval '1 minute')
         RETURNING id",
    )
    .bind(day_offset)
    .fetch_one(persist.pool())
    .await?;
    sqlx::query(
        "INSERT INTO eval.rates (rollup_id, family, metric, population, scope_kind, window_end, role,
                                 axis, class, k, n)
         VALUES ($1, 'steer_calibration', 'fire_rate', 'steerer_evaluations', 'global', now(),
                 'steerer', 'steer_valid', 'refocus', 0, 0)",
    )
    .bind(id)
    .execute(persist.pool())
    .await?;
    Ok(id)
}

#[tokio::test]
async fn load_after_reads_the_rollup_again_only_after_an_eval_rollups_change() -> anyhow::Result<()>
{
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let feed = ChangeFeed::new();
    let (_events, rx) = broadcast::channel(16);
    let shutdown = CancellationToken::new();
    spawn_change_feed_for_tests(
        &feed,
        Some(&persist),
        rx,
        shutdown.clone(),
        &TaskTracker::new(),
    );
    let older = calibrated_rollup(&persist, 2).await?;
    let first =
        CrossSessionSnapshot::load_after(&persist, &CrossSessionSnapshot::default()).await?;
    assert_eq!(first.rollup.map(|r| r.id), Some(older));

    let newer = calibrated_rollup(&persist, 1).await?;
    let quiet = CrossSessionSnapshot::load_after(&persist, &first).await?;
    assert_eq!(
        quiet.rollup.map(|r| r.id),
        Some(older),
        "no eval_rollups change on the feed, so the tick must not query the rollup"
    );
    feed.record(RowChangedTable::Requests, None);
    let unrelated = CrossSessionSnapshot::load_after(&persist, &quiet).await?;
    assert_eq!(unrelated.rollup.map(|r| r.id), Some(older));

    feed.record(RowChangedTable::EvalRollups, None);
    let changed = CrossSessionSnapshot::load_after(&persist, &unrelated).await?;
    assert_eq!(changed.rollup.map(|r| r.id), Some(newer));
    shutdown.cancel();
    db.cleanup().await
}
