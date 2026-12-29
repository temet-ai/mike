use super::*;

use chrono::{TimeDelta, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::mike_state::credit::{self, Credit};
use crate::mike_state::{MikeState, cache, local};
use crate::store::persistence::state::mike_now::MikeNowRow;

pub(crate) fn machine_row(machine: Uuid, links: Value, dependencies: Value) -> MikeNowRow {
    MikeNowRow {
        machine_uuid: machine,
        name: Some("test".to_owned()),
        up: true,
        up_basis: "heartbeat".to_owned(),
        boot_id: 1,
        boot_generation: Uuid::new_v4(),
        build_version: None,
        build_sha: None,
        started_at: Utc::now(),
        stopped_at: None,
        heartbeat_at: Some(Utc::now()),
        db_tier: "shared".to_owned(),
        binary_migration_max: None,
        ledger_max: None,
        ledger_ahead: Some(false),
        settings_version: None,
        settings_loaded_at: None,
        generation_now: None,
        settings_behind: None,
        restart_pending: None,
        listener: Some("connected".to_owned()),
        listener_since: None,
        last_notice_at: None,
        feed: Some("alive".to_owned()),
        feed_since: None,
        known_roles: Some(Vec::new()),
        expected_workers: None,
        role_counts: json!({}),
        links,
        dependencies,
        limiter_windows: json!([]),
        spend_today: json!({}),
        spend_today_usd: 0.0,
        spend_ceiling_usd: None,
    }
}

fn cached(links: Value, dependencies: Value) {
    let machine = Uuid::new_v4();
    cache().offer(MikeState {
        failing: crate::mike_state::cache::FailingNow::default(),
        read_at: Some(Utc::now()),
        machine: Some(machine),
        machines: vec![machine_row(machine, links, dependencies)],
        roles: Vec::new(),
    });
}

async fn one_answer(state: &AppState) -> (String, usize) {
    let Json(health) = health(State(state.clone())).await;
    let Json(capabilities) = capabilities(State(state.clone())).await;
    let counted = capabilities
        .capabilities
        .iter()
        .filter(|row| {
            row.affects_sessions
                && matches!(
                    row.row.state,
                    CapabilityState::Degraded | CapabilityState::Inert
                )
        })
        .count();
    (health.status.to_owned(), counted)
}

async fn fresh_state() -> anyhow::Result<AppState> {
    local::clear_for_tests();
    credit::forget_for_tests();
    AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await
}

fn agree(answer: &(String, usize)) -> bool {
    (answer.0 == "degraded") == (answer.1 > 0)
}

#[tokio::test]
async fn health_and_capabilities_read_one_state() -> anyhow::Result<()> {
    let state = fresh_state().await?;
    cached(
        json!([{"link": "steering", "condition": "unreachable", "detail": null}]),
        json!([]),
    );
    let answer = one_answer(&state).await;
    assert_eq!(
        answer.0, "degraded",
        "an unreachable session link degrades health"
    );
    assert!(agree(&answer), "{answer:?}");

    let state = fresh_state().await?;
    cached(
        json!([]),
        json!([{"dependency": "database_load", "condition": "high", "scope": ""}]),
    );
    let answer = one_answer(&state).await;
    assert_eq!(answer.0, "ok", "database load never degrades health");
    assert!(agree(&answer), "{answer:?}");
    let Json(noted) = health(State(state.clone())).await;
    assert!(
        noted
            .state
            .notices
            .iter()
            .all(|notice| notice.id != "database_load"),
        "the stored load row alone makes no notice: {:?}",
        noted.state.notices
    );

    let state = fresh_state().await?;
    cached(json!([]), json!([]));
    credit::observe_at(
        "aaaa000000000000",
        Credit::OutOfCredit,
        Utc::now() - TimeDelta::minutes(3),
    );
    let answer = one_answer(&state).await;
    assert_eq!(answer.0, "degraded", "a fresh 402 counts");
    assert!(agree(&answer), "{answer:?}");
    credit::observe_at("aaaa000000000000", Credit::Answering, Utc::now());
    let answer = one_answer(&state).await;
    assert_eq!(answer.0, "ok", "a later OpenRouter success clears it");
    assert!(agree(&answer), "{answer:?}");

    let state = fresh_state().await?;
    cached(json!([]), json!([]));
    credit::observe_at(
        "bbbb000000000000",
        Credit::OutOfCredit,
        Utc::now() - TimeDelta::minutes(16),
    );
    let answer = one_answer(&state).await;
    assert_eq!(answer.0, "ok", "a 402 older than 15 minutes reads unknown");
    assert!(agree(&answer), "{answer:?}");
    Ok(())
}

async fn state_on(database_url: &str) -> anyhow::Result<AppState> {
    let config = crate::config::ProxyConfig::try_parse_from([
        "mike",
        "--proxy-listen-addr",
        "127.0.0.1:0",
        "--inspect-listen-addr",
        "127.0.0.1:0",
        "--persist-enabled",
        "1",
        "--database-url",
        database_url,
    ])?;
    AppState::new(config).await
}

fn persistence_row(capabilities: &CapabilitiesResponse) -> Option<(CapabilityState, bool)> {
    capabilities
        .capabilities
        .iter()
        .find(|row| row.row.id == "persistence")
        .map(|row| (row.row.state, row.affects_sessions))
}

#[tokio::test]
async fn db_outage_shows_on_both_routes_while_cache_is_stale() -> anyhow::Result<()> {
    use crate::api::handlers::health::capture_outage::{
        CaptureOutageEvent, OutageReading, note_reading,
    };
    let Some(db) = crate::store::persistence::test_support::acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    local::clear_for_tests();
    let probe = crate::store::persistence::PersistHandle::connect(&db.database_url).await?;
    let machine =
        crate::store::persistence::test_support::seed_machine(probe.pool(), Uuid::new_v4()).await?;
    let down = state_on(&db.database_url).await?;
    cached(json!([]), json!([]));
    let Json(before) = health(State(down.clone())).await;
    assert!(before.persistence.reachable);

    if let Some(persist) = down.persist() {
        persist.pool().close().await;
    }
    let Json(during) = health(State(down.clone())).await;
    let Json(rows) = capabilities(State(down.clone())).await;
    assert_eq!(
        during.status, "degraded",
        "the stale cache does not hide the outage"
    );
    assert_eq!(
        persistence_row(&rows),
        Some((CapabilityState::Degraded, true))
    );
    note_reading(OutageReading::Failing("the database does not answer"));
    let announced = note_reading(OutageReading::Failing("the database does not answer"));
    assert!(matches!(announced, Some(CaptureOutageEvent::Down { .. })));

    let back = state_on(&db.database_url).await?;
    let Some(back_persist) = back.persist() else {
        anyhow::bail!("the recovered proxy has persistence");
    };
    if back_persist.host_machine().is_none() {
        back_persist.set_host_machine(machine);
    }
    let machine = back_persist.host_machine().unwrap_or(machine);
    let recovered = note_reading(OutageReading::Healthy);
    let Some(event) = recovered else {
        anyhow::bail!("recovery is announced");
    };
    crate::api::handlers::health::database_row::write(&back, &event);
    let Json(after) = health(State(back.clone())).await;
    assert!(after.persistence.reachable);
    assert_eq!(after.status, "ok", "{:?}", after.state.alerts);
    let mut stored = None;
    for _ in 0..100 {
        stored = database_row(&probe, machine).await?;
        if stored.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let Some((condition, detail)) = stored else {
        anyhow::bail!("the down period is recorded on recovery");
    };
    assert_eq!(condition, "answering");
    assert!(detail.get("last_down_since").is_some(), "{detail}");
    Ok(())
}

async fn database_row(
    persist: &crate::store::persistence::PersistHandle,
    machine: Uuid,
) -> anyhow::Result<Option<(String, Value)>> {
    Ok(sqlx::query_as(
        "SELECT condition, detail FROM state.dependencies
          WHERE machine_uuid = $1 AND dependency = 'database'",
    )
    .bind(machine)
    .fetch_optional(persist.pool())
    .await?)
}
