use std::time::Duration;

use super::*;
use crate::config::ProxyConfig;
use crate::store::persistence::pool_classes::PoolClassesConfig;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, starve_pool};
use crate::store::persistence::{PersistHandle, SchemaPolicy};
use capture_outage::OutageReading;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HOLD: Duration = Duration::from_secs(30);

async fn refresher_state_on_background_pool(
    db: &TestDbHandle,
) -> anyhow::Result<(AppState, PersistHandle)> {
    let persist = PersistHandle::connect_classed(
        &db.database_url,
        CONNECT_TIMEOUT,
        &PoolClassesConfig::default(),
        SchemaPolicy::Migrate,
    )
    .await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.background());
    Ok((state, persist))
}

async fn reading(state: &AppState) -> anyhow::Result<OutageReading> {
    read_capture_outage(state)
        .await
        .map(|(reading, _)| reading)
        .ok_or_else(|| anyhow::anyhow!("persistence is configured"))
}

#[tokio::test]
async fn a_starved_background_pool_is_not_a_capture_outage() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let (state, persist) = refresher_state_on_background_pool(&db).await?;
    let stall = starve_pool(persist.background_pool(), HOLD).await?;
    let during = reading(&state).await;
    stall.abort();
    assert_eq!(
        during?,
        OutageReading::Healthy,
        "the capture pool answers, so a busy background pool must not count against captures"
    );
    state.shutdown().cancel();
    db.cleanup().await
}

#[tokio::test]
async fn a_starved_capture_pool_reads_slow_not_unanswered() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let (state, persist) = refresher_state_on_background_pool(&db).await?;
    let stall = starve_pool(persist.capture().pool(), HOLD).await?;
    let during = reading(&state).await;
    stall.abort();
    assert_eq!(
        during?,
        OutageReading::Slow,
        "an acquire that outlasts the probe deadline is a slow database, not one that does not answer"
    );
    state.shutdown().cancel();
    db.cleanup().await
}
