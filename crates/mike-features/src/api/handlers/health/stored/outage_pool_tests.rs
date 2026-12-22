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
    let persist = crate::store::persistence::test_support::join_test_machine(persist).await?;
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

async fn reading_of_a_starved_capture_pool(state: &AppState) -> anyhow::Result<OutageReading> {
    tokio::time::pause();
    let during = reading(state).await;
    tokio::time::resume();
    during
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

async fn write_one_capture(persist: &PersistHandle) -> anyhow::Result<()> {
    let session_id = uuid::Uuid::new_v4().to_string();
    let req = crate::store::tests::make_test_request(
        Some(crate::store::models::RequestId::from_raw(95_401)),
        &session_id,
    );
    persist
        .capture()
        .insert_request_initial(&req, true, crate::store::persistence::IdMode::Ensure)
        .await?;
    Ok(())
}

#[tokio::test]
async fn saved_capture_writes_answer_the_outage_check_without_a_ping() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let (state, persist) = refresher_state_on_background_pool(&db).await?;
    write_one_capture(&persist).await?;
    let stall = starve_pool(persist.capture().pool(), HOLD).await?;
    let busy = reading_of_a_starved_capture_pool(&state).await;
    let idle = reading_of_a_starved_capture_pool(&state).await;
    stall.abort();
    assert_eq!(
        busy?,
        OutageReading::Healthy,
        "a capture saved since the last reading shows the capture pool answers: no ping, \
         so the starved pool is never asked"
    );
    assert_eq!(
        idle?,
        OutageReading::Slow,
        "with no capture written since the last reading the check pings the capture pool"
    );
    state.shutdown().cancel();
    db.cleanup().await
}

#[tokio::test]
async fn a_failed_capture_write_still_asks_the_database() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let (state, persist) = refresher_state_on_background_pool(&db).await?;
    write_one_capture(&persist).await?;
    persist.note_capture_write_outcome::<()>(&Err(sqlx::Error::PoolTimedOut.into()));
    let stall = starve_pool(persist.capture().pool(), HOLD).await?;
    let during = reading_of_a_starved_capture_pool(&state).await;
    stall.abort();
    assert_eq!(
        during?,
        OutageReading::Slow,
        "a capture write that failed since the last reading puts the database in doubt, so it is pinged"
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
    let during = reading_of_a_starved_capture_pool(&state).await;
    stall.abort();
    assert_eq!(
        during?,
        OutageReading::Slow,
        "an acquire that outlasts the probe deadline is a slow database, not one that does not answer"
    );
    state.shutdown().cancel();
    db.cleanup().await
}
