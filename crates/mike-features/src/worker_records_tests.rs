use std::time::Duration;

use chrono::NaiveDate;
use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_machine};

const WAIT_FOR_ROW: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);

async fn connect() -> anyhow::Result<(PersistHandle, TestDbHandle, Uuid)> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(&persist.pool, Uuid::new_v4()).await?;
    persist.set_host_machine(machine);
    Ok((persist, db, machine))
}

async fn live_boot(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<i64> {
    let boot_id: i64 = sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at)
         VALUES ($1, $2, 'shared', now()) RETURNING id",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .fetch_one(&persist.pool)
    .await?;
    crate::mike_state::set_current_boot(boot_id);
    Ok(boot_id)
}

type DeclinedRow = (Option<String>, Option<String>, Option<i64>);

async fn declined_rows(
    persist: &PersistHandle,
    machine: Uuid,
    worker: &str,
) -> anyhow::Result<Vec<DeclinedRow>> {
    Ok(sqlx::query_as(
        "SELECT last_outcome, last_skip, boot_id FROM state.workers
          WHERE machine_uuid = $1 AND worker = $2",
    )
    .bind(machine)
    .bind(worker)
    .fetch_all(&persist.pool)
    .await?)
}

async fn wait_for_row(
    persist: &PersistHandle,
    machine: Uuid,
    worker: &str,
) -> anyhow::Result<Vec<DeclinedRow>> {
    let deadline = tokio::time::Instant::now() + WAIT_FOR_ROW;
    loop {
        let rows = declined_rows(persist, machine, worker).await?;
        if !rows.is_empty() || tokio::time::Instant::now() >= deadline {
            return Ok(rows);
        }
        tokio::time::sleep(POLL).await;
    }
}

#[tokio::test]
async fn declined_spawn_writes_one_record() -> anyhow::Result<()> {
    let (persist, _db, machine) = connect().await?;
    let boot_id = live_boot(&persist, machine).await?;
    let mut config = ProxyConfig::for_tests_in_memory();
    config.db_resync_enabled = false;
    let mut state = AppState::new(config).await?;
    state.persist = Some(persist.clone());

    let steerer_config = state.config().steerer.clone();
    crate::steerer::spawn_steerer_fleet_with(&state, steerer_config, None);
    crate::resync::worker::spawn_resync_worker(&state);

    for (worker, reason) in [
        (crate::session_jobs::DELIVERY.name, "no_client"),
        (crate::resync::worker::WORKER.name, "disabled_setting"),
    ] {
        let rows = wait_for_row(&persist, machine, worker).await?;
        assert_eq!(
            rows,
            vec![(
                Some("declined".to_owned()),
                Some(reason.to_owned()),
                Some(boot_id)
            )],
            "{worker} leaves one declined row keyed to the live boot"
        );
    }
    Ok(())
}

#[tokio::test]
async fn eval_rollup_seeds_from_latest_day() -> anyhow::Result<()> {
    let (persist, _db, _machine) = connect().await?;
    let Some(day) = NaiveDate::from_ymd_opt(2026, 12, 6) else {
        anyhow::bail!("a fixed calendar day");
    };
    sqlx::query(
        "INSERT INTO eval.rollups (for_day, sql_version, mode, labels_as_of, finished_at)
         VALUES ($1, $2, 'scheduled', now(), now())",
    )
    .bind(day)
    .bind(crate::eval_metrics::EVAL_ROLLUP_SQL_VERSION)
    .execute(&persist.pool)
    .await?;
    let hour = crate::eval_metrics::resolve_eval_settings(&[]).rollup_hour_utc;

    let records = crate::eval_metrics::Records::open(Some(&persist)).await;

    let window = crate::eval_metrics::records::rollup_window_start(day, hour);
    assert_eq!(records.rollup.last_finished(), Some(window));
    let same_day = window + chrono::Duration::minutes(30);
    assert_eq!(records.rollup_due(same_day, hour), None);
    let next_day = window + chrono::Duration::days(1);
    assert_eq!(
        records.rollup_due(next_day, hour),
        Some(next_day),
        "the next day's window is still due"
    );
    Ok(())
}
