use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{LEASE_ROLE, TICK, store, tick};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::TestDb;

#[tokio::test]
async fn scanner_tick_without_lease_reads_nothing() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let base = PersistHandle::connect(&db.database_url).await?;
    let holder = base.clone().with_llm_machine(Uuid::new_v4());
    let follower = base.clone().with_llm_machine(Uuid::new_v4());
    assert!(holder.holds_worker_role(LEASE_ROLE, TICK).await);

    let outcome = tick(&follower, &CancellationToken::new()).await;
    assert!(outcome.is_none(), "a process without the lease scanned");
    assert_eq!(store::cursor(base.pool()).await?, None);

    let Some(scanned) = tick(&holder, &CancellationToken::new()).await else {
        anyhow::bail!("the lease holder did not scan");
    };
    scanned?;
    db.cleanup().await
}

#[tokio::test]
async fn advance_cursor_behind_the_stored_cursor_keeps_it() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let handle = PersistHandle::connect(&db.database_url).await?;
    let pool = handle.pool();

    store::advance_cursor(pool, 100).await?;
    assert_eq!(store::cursor(pool).await?, Some(100));
    store::advance_cursor(pool, 50).await?;
    assert_eq!(store::cursor(pool).await?, Some(100));
    store::advance_cursor(pool, 150).await?;
    assert_eq!(store::cursor(pool).await?, Some(150));
    store::reset_cursor(pool, 10).await?;
    assert_eq!(store::cursor(pool).await?, Some(10));
    db.cleanup().await
}
