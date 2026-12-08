use super::*;

use chrono::{TimeDelta, Utc};

use crate::mike_state::{MikeState, cache};

#[tokio::test]
async fn health_runs_no_state_view_query() -> anyhow::Result<()> {
    let state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    assert!(
        state.persist().is_none(),
        "no database: any view query would fail the route"
    );
    let read_at = Utc::now() - TimeDelta::minutes(10);
    cache().offer(MikeState {
        read_at: Some(read_at),
        ..MikeState::default()
    });
    let Json(health) = health(State(state)).await;
    assert_eq!(
        health.state.read_at,
        Some(read_at),
        "health answers from the cache it holds"
    );
    Ok(())
}
