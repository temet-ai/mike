use chrono::{DateTime, TimeZone, Utc};

use super::{NightSettings, PAIRS, Records, WORKER};
use crate::memory_workers::Skip;
use crate::mike_state::InForce;
use crate::parts::PartSettings as _;
use crate::worker_state::{DueReason, Ran, Trigger, WorkerRecord};

fn at(day: u32, hour: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, hour, 0, 0)
        .single()
        .unwrap_or_default()
}

fn detached() -> Records {
    Records {
        main: WorkerRecord::detached(WORKER),
        pairs: WorkerRecord::detached(PAIRS),
    }
}

fn two_to_six() -> NightSettings {
    NightSettings {
        start_hour_utc: 2,
        end_hour_utc: 6,
        ..NightSettings::in_force(&InForce::default())
    }
}

#[test]
fn pairs_record_is_written_on_a_tick_outside_the_window() {
    let records = detached();
    records.skipped(Skip::OutsideWindow, at(8, 12), &two_to_six());
    let pairs = records.pairs.row();
    assert!(
        pairs.updated_at.is_some(),
        "the pairs record wrote this tick"
    );
    assert_eq!(pairs.quiet_until, Some(at(9, 2)));
    assert_eq!(pairs.last_window_start, None);
}

#[tokio::test]
async fn pairs_record_after_its_window_pass_is_quiet_until_the_next_window() {
    let records = detached();
    records
        .pairs
        .ran(Ran {
            empty: false,
            due: DueReason::WindowOnce,
            window_start: Some(at(8, 2)),
            trigger: Trigger::Schedule,
        })
        .await;
    let finished = records.pairs.last_finished();
    records.skipped(Skip::Busy, at(8, 3), &two_to_six());
    let pairs = records.pairs.row();
    assert_eq!(pairs.quiet_until, Some(at(9, 2)));
    assert_eq!(pairs.last_window_start, Some(at(8, 2)));
    assert_eq!(records.pairs.last_finished(), finished);
}

#[test]
fn pairs_record_waits_in_a_window_it_has_not_finished() {
    let records = detached();
    records.skipped(
        Skip::Worker(crate::worker_state::Skip::LeaseHeldElsewhere.into()),
        at(8, 3),
        &two_to_six(),
    );
    let pairs = records.pairs.row();
    assert_eq!(pairs.last_outcome.as_deref(), Some("waiting"));
    assert_eq!(pairs.quiet_until, None);
    assert!(pairs.updated_at.is_some());
}

#[tokio::test]
async fn pairs_record_outside_the_window_is_alive_for_the_live_boot() -> anyhow::Result<()> {
    use chrono::Timelike;
    use mike_base::store::persistence::state::PgStateSink;
    use mike_base::store::persistence::test_support::{acquire_ephemeral_db, seed_machine};

    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = crate::store::persistence::PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(persist.pool(), uuid::Uuid::new_v4()).await?;
    persist.set_host_machine(machine);
    let live: i64 = sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at)
         VALUES ($1, $2, 'shared', now()) RETURNING id",
    )
    .bind(machine)
    .bind(uuid::Uuid::new_v4())
    .fetch_one(persist.pool())
    .await?;
    mike_base::mike_state::set_current_boot(live);
    let queue = mike_base::state_store::queue();
    queue.set_accepting(true);

    let now = Utc::now();
    let closed = NightSettings {
        start_hour_utc: (now.hour() + 2) % 24,
        end_hour_utc: (now.hour() + 3) % 24,
        ..two_to_six()
    };
    let records = Records::open(Some(&persist)).await;
    records.skipped(Skip::OutsideWindow, now, &closed);
    let sink = PgStateSink {
        persist: persist.clone(),
        machine,
    };
    mike_base::state_store::writer::flush_once(queue, &sink, true).await;

    let alive: bool = sqlx::query_scalar(
        "SELECT boot_id = $3
                AND updated_at > now() - make_interval(secs => 2 * record_interval_secs)
                AND quiet_until > now()
           FROM state.workers WHERE machine_uuid = $1 AND worker = $2",
    )
    .bind(machine)
    .bind(PAIRS.name)
    .bind(live)
    .fetch_one(persist.pool())
    .await?;
    assert!(alive, "the pairs record passes the Done-when 2 condition");
    drop(records);
    persist.pool().close().await;
    db.cleanup().await
}

#[test]
fn pairs_record_is_skipped_when_tuning_is_off() {
    let records = detached();
    records.skipped(Skip::Off, at(8, 3), &two_to_six());
    assert_eq!(records.pairs.row().last_outcome.as_deref(), Some("skipped"));
}
