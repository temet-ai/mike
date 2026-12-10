use crate::change_feed::ChangeFeed;
use crate::cross_session::CrossSessionSnapshot;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};

struct Machines {
    db: TestDbHandle,
    here: PersistHandle,
    other: PersistHandle,
    feed: ChangeFeed,
}

async fn machines() -> anyhow::Result<Option<Machines>> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(None);
    };
    let here = PersistHandle::connect(&db.database_url).await?;
    let other = PersistHandle::connect(&db.database_url).await?;
    let feed = ChangeFeed::new();
    here.attach_change_feed(feed.clone());
    here.settings_changed();
    Ok(Some(Machines {
        db,
        here,
        other,
        feed,
    }))
}

async fn finished_rollup(persist: &PersistHandle) -> anyhow::Result<i64> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO eval.rollups (for_day, sql_version, mode, labels_as_of, finished_at)
         VALUES (current_date, 'snapshot-test', 'manual', now(), now() - interval '1 minute')
         RETURNING id",
    )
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
async fn ticks_keep_the_rollup_until_the_feed_reports_a_rollup_change() -> anyhow::Result<()> {
    let Some(m) = machines().await? else {
        return Ok(());
    };
    let first = CrossSessionSnapshot::load_now(&m.here).await?;
    let warm = CrossSessionSnapshot::load_after(&m.here, &first).await?;
    let finished = finished_rollup(&m.other).await?;
    let second = CrossSessionSnapshot::load_after(&m.here, &warm).await?;
    let third = CrossSessionSnapshot::load_after(&m.here, &second).await?;
    assert_eq!(second.rollup, warm.rollup, "a tick re-read eval.rollups");
    assert_eq!(third.rollup, warm.rollup, "a tick re-read eval.rollups");
    m.feed.record(RowChangedTable::EvalRollups, None);
    let after = CrossSessionSnapshot::load_after(&m.here, &third).await?;
    assert_eq!(after.rollup.map(|r| r.id), Some(finished));
    m.db.cleanup().await
}
