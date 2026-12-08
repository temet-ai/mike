use chrono::{DateTime, TimeZone, Utc};

use super::{PAIRS, Records, WORKER};
use crate::analysis::rerank::RerankNightly;
use crate::memory_workers::Skip;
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

fn two_to_six() -> RerankNightly {
    RerankNightly {
        start_hour_utc: 2,
        end_hour_utc: 6,
        ..RerankNightly::default()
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
    records.skipped(Skip::NotLeader, at(8, 3), &two_to_six());
    let pairs = records.pairs.row();
    assert_eq!(pairs.last_outcome.as_deref(), Some("waiting"));
    assert_eq!(pairs.quiet_until, None);
    assert!(pairs.updated_at.is_some());
}

#[test]
fn pairs_record_is_skipped_when_tuning_is_off() {
    let records = detached();
    records.skipped(Skip::Off, at(8, 3), &two_to_six());
    assert_eq!(records.pairs.row().last_outcome.as_deref(), Some("skipped"));
}
