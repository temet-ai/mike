use std::time::Duration;

use tokio::time::Instant;

use super::{Pass, Schedule, TICK, TOGGLE_POLL, WORKER, watch};
use crate::mike_state::InForce;
use crate::store::models::{ProxyEvent, RequestId};
use crate::worker_state::WorkerRecord;

fn schedule(next_regular: Instant) -> Schedule {
    Schedule {
        events: None,
        next_regular,
        event_due: None,
        off_check: Instant::now(),
    }
}

#[tokio::test]
async fn wake_while_disabled_rechecks_the_toggle_within_the_poll() {
    let idle = schedule(Instant::now() + TICK);
    let wake = idle.wake(false);
    assert!(wake <= Instant::now() + TOGGLE_POLL);
}

#[tokio::test]
async fn wake_while_enabled_never_sleeps_past_the_toggle_poll() {
    let idle = schedule(Instant::now() + TICK);
    let wake = idle.wake(true);
    assert!(wake <= Instant::now() + TOGGLE_POLL);
}

#[tokio::test]
async fn restart_on_enable_makes_a_regular_pass_due_at_once() {
    let start = Instant::now();
    let mut idle = schedule(start + TICK);
    idle.event_due = Some(start + Duration::from_secs(1));
    idle.restart(true);
    assert_eq!(idle.event_due, None);
    assert_eq!(idle.due(Instant::now()), Some(Pass::Regular));
}

#[tokio::test]
async fn restart_on_disable_drops_a_pending_event_pass() {
    let start = Instant::now();
    let mut idle = schedule(start + TICK);
    idle.event_due = Some(start);
    idle.restart(false);
    assert_eq!(idle.due(Instant::now()), None);
}

#[tokio::test(start_paused = true)]
async fn switched_off_watch_is_recorded_while_events_keep_arriving() {
    let (events, receiver) = tokio::sync::broadcast::channel(16);
    let toggles = InForce::default();
    assert!(!toggles.toggles().wright);
    let record = WorkerRecord::detached(WORKER);
    let shutdown = tokio_util::sync::CancellationToken::new();
    let schedule = Schedule::new(receiver);
    let traffic = async {
        for _ in 0..58 {
            let _received = events.send(ProxyEvent::ToolUseEnd {
                id: RequestId::next(),
            });
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        shutdown.cancel();
    };
    let passes = std::cell::Cell::new(0);
    tokio::join!(
        traffic,
        watch(schedule, &toggles, &record, &shutdown, |_| {
            passes.set(passes.get() + 1);
            async {}
        })
    );
    assert_eq!(record.last_skip().as_deref(), Some("toggle_off"));
    assert_eq!(record.counts_for_tests().skips, 4);
    assert_eq!(passes.get(), 0);
}
