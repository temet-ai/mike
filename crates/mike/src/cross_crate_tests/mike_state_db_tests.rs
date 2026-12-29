use std::time::Duration;

use chrono::Utc;
use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::mike_state::{ReloadCause, listener};
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_machine};

type BootListenerRow = (
    Option<String>,
    Option<chrono::DateTime<Utc>>,
    chrono::DateTime<Utc>,
);

async fn state_on(db: &TestDbHandle, machine: Uuid) -> anyhow::Result<AppState> {
    let config = ProxyConfig::try_parse_from([
        "mike",
        "--proxy-listen-addr",
        "127.0.0.1:0",
        "--inspect-listen-addr",
        "127.0.0.1:0",
        "--persist-enabled",
        "1",
        "--database-url",
        &db.database_url,
    ])?;
    let state = AppState::new(config).await?;
    let persist = state
        .persist()
        .ok_or_else(|| anyhow::anyhow!("persist enabled"))?;
    persist.set_host_machine(machine);
    state.in_force.reload(persist, ReloadCause::Reload).await?;
    Ok(state)
}

async fn fresh() -> anyhow::Result<(TestDbHandle, Uuid)> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(persist.pool(), Uuid::new_v4()).await?;
    Ok((db, machine))
}

fn persist_of(state: &AppState) -> anyhow::Result<&PersistHandle> {
    state
        .persist()
        .ok_or_else(|| anyhow::anyhow!("persist enabled"))
}

async fn eventually(mut check: impl AsyncFnMut() -> anyhow::Result<bool>) -> anyhow::Result<()> {
    for _ in 0..100 {
        if check().await? {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    anyhow::bail!("the condition did not hold within 5 s")
}

async fn flip_reminders(persist: &PersistHandle, enabled: bool) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE config.feature_toggles SET enabled = $1, operator_set = true WHERE key = 'reminders'",
    )
    .bind(enabled)
    .execute(persist.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn frozen_toggles_survive_restart() -> anyhow::Result<()> {
    let (db, machine) = fresh().await?;
    let first = state_on(&db, machine).await?;
    let persist = persist_of(&first)?;
    let session = Uuid::new_v4();
    let frozen = first.resolve_session_toggles(&session.to_string());
    eventually(async || Ok(persist.load_toggle_freeze(session).await?.is_some())).await?;
    flip_reminders(persist, !frozen.reminders).await?;
    first.in_force.reload(persist, ReloadCause::Reload).await?;
    assert_ne!(first.in_force.version(), frozen.version);

    let restarted = state_on(&db, machine).await?;
    let loaded = crate::state::toggle_freeze::boot_load(&restarted, Duration::from_secs(5)).await;
    assert!(loaded.is_some_and(|count| count >= 1));
    let again = restarted.resolve_session_toggles(&session.to_string());
    assert_eq!(again.version, frozen.version);
    assert_eq!(again.reminders, frozen.reminders);
    Ok(())
}

#[tokio::test]
async fn toggle_freeze_sweep_drops_rows_past_30_days() -> anyhow::Result<()> {
    let (db, machine) = fresh().await?;
    let persist = PersistHandle::connect(&db.database_url).await?;
    let (old, recent) = (Uuid::new_v4(), Uuid::new_v4());
    sqlx::query(
        "INSERT INTO state.session_toggle_freezes (session_uuid, machine_uuid, toggles, frozen_at)
         SELECT s, $3, '{}', now() - make_interval(days => d)
           FROM unnest($1::uuid[], $2::int[]) AS u(s, d)",
    )
    .bind(vec![old, recent])
    .bind(vec![31_i32, 1])
    .bind(machine)
    .execute(persist.pool())
    .await?;
    crate::retention_worker::sweep_toggle_freezes(&persist, Utc::now(), 1_000).await;
    assert!(persist.load_toggle_freeze(old).await?.is_none());
    assert!(persist.load_toggle_freeze(recent).await?.is_some());
    Ok(())
}

async fn boot_row(
    persist: &PersistHandle,
    machine: Uuid,
    expected: &[&str],
) -> anyhow::Result<i64> {
    let names: Vec<String> = expected.iter().map(|name| (*name).to_owned()).collect();
    Ok(sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at,
                                  known_roles, expected_workers)
         VALUES ($1, $2, 'shared', now(), '{}', $3) RETURNING id",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .bind(&names)
    .fetch_one(persist.pool())
    .await?)
}

async fn worker_row(
    persist: &PersistHandle,
    machine: Uuid,
    worker: &str,
    boot: i64,
    outcome: &str,
    minutes_ago: i64,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO state.workers (machine_uuid, worker, boot_id, cadence_kind,
                                    record_interval_secs, last_outcome, updated_at)
         VALUES ($1, $2, $3, 'every', 60, $4, now() - make_interval(mins => $5::int))",
    )
    .bind(machine)
    .bind(worker)
    .bind(boot)
    .bind(outcome)
    .bind(minutes_ago)
    .execute(persist.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn expected_worker_set_matches_records_for_current_boot() -> anyhow::Result<()> {
    let (db, machine) = fresh().await?;
    let persist = PersistHandle::connect(&db.database_url).await?;
    let earlier = boot_row(&persist, machine, &["alive", "old_boot", "no_checkout_job"]).await?;
    tokio::time::sleep(Duration::from_millis(20)).await;
    let current = boot_row(&persist, machine, &["alive", "old_boot", "no_checkout_job"]).await?;
    worker_row(&persist, machine, "alive", current, "ran", 0).await?;
    worker_row(&persist, machine, "old_boot", earlier, "ran", 0).await?;
    worker_row(
        &persist,
        machine,
        "no_checkout_job",
        current,
        "declined",
        600,
    )
    .await?;
    worker_row(&persist, machine, "stray", current, "ran", 0).await?;
    let problems = persist.expected_worker_problems(machine).await?;
    assert_eq!(
        problems,
        vec![
            ("missing".to_owned(), "old_boot".to_owned()),
            ("unexpected".to_owned(), "stray".to_owned()),
        ]
    );
    Ok(())
}

#[tokio::test]
async fn the_views_session_job_roles_are_those_the_workers_declare() -> anyhow::Result<()> {
    let (db, _) = fresh().await?;
    let persist = PersistHandle::connect(&db.database_url).await?;
    let mut declared: Vec<(String, String)> = crate::serve::worker_specs::WORKERS
        .iter()
        .filter(|spec| spec.name.starts_with("session_job:"))
        .filter_map(|spec| {
            spec.role
                .map(|role| (spec.name.to_owned(), role.name.to_owned()))
        })
        .collect();
    declared.sort();
    let mut listed: Vec<(String, String)> =
        sqlx::query_as("SELECT worker, role FROM state.session_job_roles")
            .fetch_all(persist.pool())
            .await?;
    listed.sort();
    assert!(!declared.is_empty());
    assert_eq!(listed, declared);
    Ok(())
}

#[tokio::test]
async fn listener_facts_reach_boot_row_when_boot_is_recorded_late() -> anyhow::Result<()> {
    let (db, machine) = fresh().await?;
    let state = state_on(&db, machine).await?;
    let persist = persist_of(&state)?.clone();
    listener::set(listener::ListenerState::Connected);
    let connected_since = listener::current().map(|fact| fact.since);
    tokio::time::sleep(Duration::from_millis(20)).await;
    let boot = boot_row(&persist, machine, &[]).await?;
    let shutdown = tokio_util::sync::CancellationToken::new();
    let running = tokio::spawn(crate::mike_state::boot_live::run(
        persist.clone(),
        state.in_force.clone(),
        shutdown.clone(),
    ));
    crate::mike_state::set_current_boot(boot);
    let mut row: Option<BootListenerRow> = None;
    eventually(async || {
        row = sqlx::query_as(
            "SELECT listener, listener_since, started_at FROM state.boots WHERE id = $1",
        )
        .bind(boot)
        .fetch_optional(persist.pool())
        .await?;
        Ok(row
            .as_ref()
            .is_some_and(|(listener, _, _)| listener.is_some()))
    })
    .await?;
    shutdown.cancel();
    let _ = running.await;
    let Some((listener, since, started_at)) = row else {
        anyhow::bail!("no boot row");
    };
    assert_eq!(listener.as_deref(), Some("connected"));
    assert_eq!(since, connected_since);
    assert!(since.is_some_and(|since| since < started_at));
    Ok(())
}

#[tokio::test]
async fn in_force_version_moves_on_change_and_frozen_session_keeps_its_version()
-> anyhow::Result<()> {
    let (db, machine) = fresh().await?;
    let state = state_on(&db, machine).await?;
    crate::db_listener::spawn_listener(&state);
    eventually(async || Ok(listener::is_connected())).await?;
    let session = Uuid::new_v4().to_string();
    let frozen = state.resolve_session_toggles(&session);
    let before = state.in_force.version();
    let other = PersistHandle::connect(&db.database_url).await?;
    flip_reminders(&other, !frozen.reminders).await?;
    eventually(async || Ok(state.in_force.version() > before)).await?;
    let found = crate::state::toggle_freeze::frozen_for_delivery(&state, &session).await;
    let shown = crate::state::toggle_freeze::report(found.as_ref(), state.in_force.version());
    assert_eq!(shown.frozen_version, before);
    assert_eq!(shown.in_force_version, state.in_force.version());
    assert_ne!(shown.frozen_version, shown.in_force_version);
    assert_eq!(
        state.resolve_session_toggles(&session).reminders,
        frozen.reminders
    );
    state.shutdown().cancel();
    Ok(())
}

#[tokio::test]
async fn setting_written_while_listener_backing_off_applies_after_reconnect() -> anyhow::Result<()>
{
    let (db, machine) = fresh().await?;
    let state = state_on(&db, machine).await?;
    let reloader = crate::db_listener::spawn_config_reloader(&state);
    listener::set(listener::ListenerState::BackingOff);
    let before = state.in_force.version();
    flip_reminders(persist_of(&state)?, true).await?;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        state.in_force.version(),
        before,
        "nothing reloads while the listener is down"
    );
    crate::db_listener::reconnected_for_tests(&state, &reloader);
    eventually(async || Ok(state.in_force.version() > before)).await?;
    assert_eq!(
        listener::current().map(|fact| fact.state),
        Some(listener::ListenerState::Connected)
    );
    state.shutdown().cancel();
    Ok(())
}
