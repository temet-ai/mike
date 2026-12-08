use chrono::{TimeZone, Utc};

use super::records::rollup_window;
use super::{ROLLUP, Records, WORKER, gated_daily_pass, resolve_eval_settings, thresholds};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::pool_classes::PoolClasses;
use crate::worker_state::WorkerRecord;

fn detached() -> Records {
    Records {
        main: WorkerRecord::detached(WORKER),
        rollup: WorkerRecord::detached(ROLLUP),
    }
}

fn unreachable_persist() -> anyhow::Result<PersistHandle> {
    let pool =
        sqlx::postgres::PgPoolOptions::new().connect_lazy("postgres://mike@127.0.0.1:1/closed")?;
    Ok(PersistHandle::from_pools(PoolClasses::single(pool)))
}

#[tokio::test]
async fn eval_tick_that_is_not_the_rollup_tick_writes_the_rollup_record() -> anyhow::Result<()> {
    let records = detached();
    let settings = resolve_eval_settings(&[]);
    if let Some(window) = rollup_window(Utc::now(), settings.rollup_hour_utc) {
        records.rollup_ran(window).await;
    }
    let persist = unreachable_persist()?;
    gated_daily_pass(&persist, &settings, &thresholds(&settings), Some(&records)).await;
    let rollup = records.rollup.row();
    assert_eq!(rollup.last_outcome.as_deref(), Some("waiting"));
    assert!(
        rollup.updated_at.is_some(),
        "the rollup record wrote this tick"
    );
    assert!(rollup.quiet_until.is_some_and(|until| until > Utc::now()));
    Ok(())
}

#[test]
fn rollup_record_between_runs_is_quiet_until_the_next_rollup_hour() {
    let records = detached();
    let noon = Utc
        .with_ymd_and_hms(2026, 12, 8, 12, 0, 0)
        .single()
        .unwrap_or_default();
    records.rollup_between_runs(noon, 3);
    let next_day = Utc
        .with_ymd_and_hms(2026, 12, 9, 3, 0, 0)
        .single()
        .unwrap_or_default();
    assert_eq!(records.rollup.row().quiet_until, Some(next_day));
    let one_am = Utc
        .with_ymd_and_hms(2026, 12, 8, 1, 0, 0)
        .single()
        .unwrap_or_default();
    records.rollup_between_runs(one_am, 3);
    let same_day = Utc
        .with_ymd_and_hms(2026, 12, 8, 3, 0, 0)
        .single()
        .unwrap_or_default();
    assert_eq!(records.rollup.row().quiet_until, Some(same_day));
}
