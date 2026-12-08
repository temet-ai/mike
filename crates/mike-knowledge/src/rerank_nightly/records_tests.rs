use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::Records;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_machine};

#[tokio::test]
async fn rerank_nightly_seeds_from_pass_trace() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(persist.pool(), Uuid::new_v4()).await?;
    persist.set_host_machine(machine);
    let traced: DateTime<Utc> = sqlx::query_scalar(
        "INSERT INTO memory.search_tuning_passes (ran_at, outcome, graded_events)
         VALUES (date_trunc('milliseconds', now()) - interval '3 hours', 'too_few_grades', 0)
         RETURNING ran_at",
    )
    .fetch_one(persist.pool())
    .await?;

    let records = Records::open(Some(&persist)).await;

    assert_eq!(records.main.last_finished(), Some(traced));
    assert_eq!(records.pairs.last_finished(), None);
    let stored: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT last_finished_at FROM state.workers WHERE machine_uuid = $1 AND worker = $2",
    )
    .bind(machine)
    .bind(super::WORKER.name)
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(stored, Some(traced));
    drop(records);
    persist.pool().close().await;
    db.cleanup().await
}
