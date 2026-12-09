use super::*;

use chrono::{TimeDelta, Utc};

use crate::mike_state::{MikeState, cache};

#[tokio::test]
async fn health_runs_no_state_view_query() -> anyhow::Result<()> {
    let mut state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    let persist = crate::store::persistence::PersistHandle::unreachable_for_tests()?;
    persist.set_host_machine(uuid::Uuid::new_v4());
    persist.pool().close().await;
    state.persist = Some(persist);
    let read_at = Utc::now() - TimeDelta::minutes(10);
    cache().offer(MikeState {
        read_at: Some(read_at),
        ..MikeState::default()
    });
    let Json(health) = health(State(state)).await;
    assert!(
        matches!(health.status, "ok" | "degraded"),
        "the route answers with a status: {}",
        health.status
    );
    assert_eq!(
        health.state.read_at,
        Some(read_at),
        "health answers from the cache it holds"
    );
    Ok(())
}
