use std::sync::Arc;

use arc_swap::ArcSwap;

use super::{CrossSessionWorker, PASSED_ELSEWHERE};
use crate::feature_toggles::FeatureToggles;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::steerer_repo::SteererPersist as _;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};

struct Machines {
    db: TestDbHandle,
    here: PersistHandle,
    other: PersistHandle,
}

async fn machines() -> anyhow::Result<Option<Machines>> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(None);
    };
    let here = PersistHandle::connect(&db.database_url).await?;
    let other = PersistHandle::connect(&db.database_url).await?;
    Ok(Some(Machines { db, here, other }))
}

fn worker(persist: &PersistHandle) -> CrossSessionWorker {
    CrossSessionWorker {
        persist: persist.clone(),
        toggles: Arc::new(ArcSwap::from_pointee(FeatureToggles::default())),
        publisher: None,
    }
}

async fn finished_rollup(persist: &PersistHandle) -> anyhow::Result<i64> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO eval.rollups (for_day, sql_version, mode, labels_as_of, finished_at)
         VALUES (current_date, 'worker-test', 'manual', now(), now() - interval '1 minute')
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
async fn a_rollup_generation_is_passed_once_across_processes_and_restarts() -> anyhow::Result<()> {
    let Some(m) = machines().await? else {
        return Ok(());
    };
    let rollup = finished_rollup(&m.here).await?;
    let first = worker(&m.here).tick(&mut None).await?;
    assert_eq!(first.rollup_id, Some(rollup));
    assert!(first.new_generation);
    assert_ne!(first.pass_outcome.as_deref(), Some(PASSED_ELSEWHERE));
    let elsewhere = worker(&m.other).tick(&mut None).await?;
    assert_eq!(elsewhere.pass_outcome.as_deref(), Some(PASSED_ELSEWHERE));
    let restarted = worker(&m.here).tick(&mut None).await?;
    assert_eq!(restarted.pass_outcome.as_deref(), Some(PASSED_ELSEWHERE));
    let attempts: i32 =
        sqlx::query_scalar("SELECT attempts FROM steering.threshold_pass_runs WHERE rollup_id = $1")
            .bind(rollup)
            .fetch_one(m.here.pool())
            .await?;
    assert_eq!(attempts, 1, "the threshold pass ran more than once");
    m.db.cleanup().await
}

#[tokio::test]
async fn a_held_generation_claim_keeps_other_processes_out() -> anyhow::Result<()> {
    let Some(m) = machines().await? else {
        return Ok(());
    };
    let rollup = finished_rollup(&m.here).await?;
    let Some(held) = m.here.steerer().claim_generation_passes(rollup).await? else {
        anyhow::bail!("an unclaimed generation was refused");
    };
    let blocked = m.other.steerer().claim_generation_passes(rollup).await?;
    assert!(blocked.is_none(), "two processes claimed one generation");
    held.release().await?;
    let Some(after) = m.other.steerer().claim_generation_passes(rollup).await? else {
        anyhow::bail!("a released generation with no pass run stayed claimed");
    };
    after.release().await?;
    m.db.cleanup().await
}
