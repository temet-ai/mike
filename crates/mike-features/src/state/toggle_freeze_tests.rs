use std::time::{Duration, Instant};

use clap::Parser;

use super::*;
use crate::config::ProxyConfig;
use crate::config::load::CliOverrides;
use crate::feature_toggles::FeatureToggles;

async fn ephemeral_state() -> anyhow::Result<AppState> {
    let overrides = CliOverrides::try_parse_from(["mike", "--persist-enabled", "0"])?;
    let config: ProxyConfig =
        crate::config::load::load_with(overrides, &crate::environment::MapEnvironment::isolated())?;
    AppState::new(config).await
}

#[tokio::test]
async fn frozen_session_keeps_its_version() -> anyhow::Result<()> {
    let state = ephemeral_state().await?;
    state.in_force.set_version_for_tests(3);
    let first = state.resolve_session_toggles("session-v3");
    assert_eq!(first.version, Some(3));
    state.in_force.set_toggles(FeatureToggles {
        reminders: !first.reminders,
        ..FeatureToggles::default()
    });
    state.in_force.set_version_for_tests(4);
    let again = state.resolve_session_toggles("session-v3");
    assert_eq!(again.version, Some(3));
    assert_eq!(again.reminders, first.reminders);
    assert_eq!(state.resolve_session_toggles("session-v4").version, Some(4));
    Ok(())
}

#[tokio::test]
async fn freeze_miss_reads_no_database() -> anyhow::Result<()> {
    let mut state = ephemeral_state().await?;
    let pool =
        sqlx::postgres::PgPoolOptions::new().connect_lazy("postgres://mike@127.0.0.1:1/closed")?;
    let persist = crate::store::persistence::PersistHandle::from_pools(
        crate::store::persistence::pool_classes::PoolClasses::single(pool),
    );
    persist.set_host_machine(uuid::Uuid::new_v4());
    persist.pool().close().await;
    state.persist = Some(persist);
    state.in_force.set_version_for_tests(9);
    let session = uuid::Uuid::new_v4().to_string();
    let started = Instant::now();
    let resolved = state.resolve_session_toggles(&session);
    assert!(started.elapsed() < Duration::from_millis(50));
    assert_eq!(resolved.version, Some(9));
    Ok(())
}

#[test]
fn pre_change_session_reports_unknown_version() {
    let before = Frozen {
        toggles: std::sync::Arc::new(ResolvedToggles::from_overlay(
            &FeatureToggles::default(),
            &crate::settings::SettingsOverlay::default(),
        )),
        machine: None,
        basis: FrozenBasis::Stored,
    };
    let shown = report(Some(&before), Some(12));
    assert_eq!(shown.frozen_version, None);
    assert_eq!(shown.basis, "unknown");
    assert_eq!(shown.in_force_version, Some(12));
    assert_eq!(report(None, Some(12)).basis, "unknown");
}
