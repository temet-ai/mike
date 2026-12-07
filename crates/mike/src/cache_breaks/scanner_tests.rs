use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{LEASE_ROLE, Scanned, TICK, store, tick};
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

    let outcome = tick(
        &follower,
        &CancellationToken::new(),
        &mut Scanned::default(),
    )
    .await;
    assert!(outcome.is_none(), "a process without the lease scanned");
    assert_eq!(store::cursor(base.pool()).await?, None);

    let Some(scanned) = tick(&holder, &CancellationToken::new(), &mut Scanned::default()).await
    else {
        anyhow::bail!("the lease holder did not scan");
    };
    scanned?;
    db.cleanup().await
}

#[tokio::test]
async fn scanner_tick_with_nothing_newly_settled_skips_the_cursor_read() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let holder = PersistHandle::connect(&db.database_url)
        .await?
        .with_llm_machine(Uuid::new_v4());
    let shutdown = CancellationToken::new();
    let mut scanned = Scanned::default();
    let Some(first) = tick(&holder, &shutdown, &mut scanned).await else {
        anyhow::bail!("the lease holder did not scan");
    };
    first?;

    let behind = -5;
    store::reset_cursor(holder.pool(), behind).await?;

    let Some(idle) = tick(&holder, &shutdown, &mut scanned).await else {
        anyhow::bail!("the lease holder did not scan");
    };
    idle?;
    assert_eq!(
        store::cursor(holder.pool()).await?,
        Some(behind),
        "an idle tick read and advanced the scan cursor though nothing new had settled"
    );

    let Some(fresh) = tick(&holder, &shutdown, &mut Scanned::default()).await else {
        anyhow::bail!("the lease holder did not scan");
    };
    fresh?;
    assert_eq!(
        store::cursor(holder.pool()).await?,
        Some(0),
        "a first pass did not read and advance the scan cursor"
    );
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
