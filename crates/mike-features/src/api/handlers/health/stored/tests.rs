use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn at(secs: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp(1_700_000_000 + secs, 0).unwrap_or_default()
}

#[test]
fn age_counts_whole_seconds_since_refresh() {
    let stored = Stored {
        value: 1,
        refreshed_at: at(0),
    };
    assert_eq!(stored.age_secs(at(45)), 45);
    assert_eq!(stored.age_secs(at(-5)), 0);
}

#[test]
fn renew_takes_the_fresh_value_and_stamps_it() {
    let previous = Stored {
        value: 1,
        refreshed_at: at(0),
    };
    let renewed = renew(Some(&previous), Some(2), at(60));
    assert_eq!(
        renewed,
        Some(Stored {
            value: 2,
            refreshed_at: at(60)
        })
    );
}

#[test]
fn renew_keeps_the_old_value_and_old_stamp_when_the_read_failed() {
    let previous = Stored {
        value: 1,
        refreshed_at: at(0),
    };
    let renewed = renew(Some(&previous), None, at(60));
    assert_eq!(renewed, Some(previous));
    assert_eq!(renew::<i64>(None, None, at(60)), None);
}

#[test]
fn renewed_sections_advance_only_the_sections_that_were_read() {
    let first = StoredSections::default().renewed(
        Readings {
            knowledge: Some(serde_json::json!({"ready": 1})),
            turns: Some(TurnCounts {
                closed_unembedded: Some(2),
                open_unembedded: Some(1),
            }),
            turns_through: None,
            capture_activity: None,
            capture_activity_through: None,
        },
        at(0),
    );
    let second = first.renewed(
        Readings {
            knowledge: Some(serde_json::json!({"ready": 2})),
            ..Readings::default()
        },
        at(60),
    );
    assert_eq!(
        second.knowledge.map(|section| section.refreshed_at),
        Some(at(60))
    );
    assert_eq!(second.turns, first.turns);
}

#[tokio::test]
async fn refresh_runs_once_per_tick_and_stops_when_ticks_end() {
    let (send, receive) = tokio::sync::mpsc::channel::<()>(4);
    let runs = std::sync::Arc::new(AtomicUsize::new(0));
    let counter = runs.clone();
    let task = tokio::spawn(refresh_on_ticks(
        tokio_util::sync::CancellationToken::new(),
        tokio_stream::wrappers::ReceiverStream::new(receive),
        move || {
            let counter = counter.clone();
            async move {
                counter.fetch_add(1, Ordering::SeqCst);
            }
        },
    ));
    assert!(send.send(()).await.is_ok());
    assert!(send.send(()).await.is_ok());
    assert!(send.send(()).await.is_ok());
    drop(send);
    assert!(task.await.is_ok());
    assert_eq!(runs.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn refresh_stops_on_shutdown_without_another_run() {
    let shutdown = tokio_util::sync::CancellationToken::new();
    shutdown.cancel();
    let runs = std::sync::Arc::new(AtomicUsize::new(0));
    let counter = runs.clone();
    refresh_on_ticks(shutdown, tokio_stream::pending::<()>(), move || {
        let counter = counter.clone();
        async move {
            counter.fetch_add(1, Ordering::SeqCst);
        }
    })
    .await;
    assert_eq!(runs.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_hung_read_is_cut_short_by_its_deadline() {
    let hung = std::future::pending::<Result<i64, String>>();
    let read = read_bounded(hung, std::future::ready(()), "test").await;
    assert_eq!(read, None);
}

#[tokio::test]
async fn a_read_that_finishes_before_its_deadline_keeps_its_value() {
    let done = std::future::ready(Ok::<_, String>(5));
    let read = read_bounded(done, std::future::pending(), "test").await;
    assert_eq!(read, Some(5));
}

#[test]
fn outage_reading_timed_out_probe_is_slow() {
    assert_eq!(
        outage_reading(probe::ProbeState::TimedOut, false),
        capture_outage::OutageReading::Slow
    );
}

#[test]
fn outage_reading_refused_probe_is_an_outage() {
    assert_eq!(
        outage_reading(probe::ProbeState::Failed, false),
        capture_outage::OutageReading::Failing("the database does not answer")
    );
}

#[test]
fn outage_reading_stalled_captures_is_an_outage_whatever_the_probe() {
    for state in [probe::ProbeState::Ok, probe::ProbeState::TimedOut] {
        assert_eq!(
            outage_reading(state, true),
            capture_outage::OutageReading::Failing("captures are not being written")
        );
    }
}

fn sidecar_session(id: &str, sidecar_at: i64) -> gap::SessionActivity {
    gap::SessionActivity {
        session_id: id.to_owned(),
        first_seen_at: at(sidecar_at - 600),
        last_work_at: Some(at(sidecar_at - 600)),
        last_sidecar_at: Some(at(sidecar_at)),
    }
}

fn read_through(rows: Vec<gap::SessionActivity>, newest_capture: i64) -> StoredSections {
    StoredSections::default().renewed(
        Readings {
            capture_activity: Some(rows),
            capture_activity_through: Some(at(newest_capture)),
            ..Readings::default()
        },
        at(newest_capture),
    )
}

#[test]
fn no_capture_in_the_lookback_answers_empty_without_a_query() {
    let now = at(10_000);
    let idle = now - chrono::Duration::seconds(gap::CAPTURE_GAP_LOOKBACK_SECS + 1);
    assert_eq!(
        plan_activity_read(&StoredSections::default(), Some(idle), now),
        ActivityRead::Empty
    );
    let stored = read_through(vec![sidecar_session("s", 100)], 100);
    assert_eq!(
        plan_activity_read(&stored, Some(idle), now),
        ActivityRead::Empty
    );
}

#[test]
fn an_unchanged_newest_capture_keeps_the_reading_without_a_query() {
    let stored = read_through(vec![sidecar_session("s", 100)], 100);
    assert_eq!(
        plan_activity_read(&stored, Some(at(100)), at(160)),
        ActivityRead::Keep(vec![sidecar_session("s", 100)])
    );
}

#[test]
fn a_kept_reading_drops_sessions_whose_sidecar_left_the_lookback() {
    let stored = read_through(
        vec![sidecar_session("old", 100), sidecar_session("new", 1_800)],
        1_800,
    );
    let now = at(100 + gap::CAPTURE_GAP_LOOKBACK_SECS + 1);
    assert_eq!(
        plan_activity_read(&stored, Some(at(1_800)), now),
        ActivityRead::Keep(vec![sidecar_session("new", 1_800)])
    );
}

#[test]
fn a_new_capture_or_an_unknown_one_queries() {
    let stored = read_through(vec![sidecar_session("s", 100)], 100);
    assert_eq!(
        plan_activity_read(&stored, Some(at(101)), at(160)),
        ActivityRead::Query
    );
    assert_eq!(
        plan_activity_read(&stored, None, at(160)),
        ActivityRead::Query
    );
    assert_eq!(
        plan_activity_read(&StoredSections::default(), Some(at(100)), at(160)),
        ActivityRead::Query
    );
}

#[test]
fn a_failed_activity_read_keeps_the_old_through_mark() {
    let stored = read_through(vec![sidecar_session("s", 100)], 100);
    let after_failure = stored.renewed(
        Readings {
            capture_activity_through: Some(at(200)),
            ..Readings::default()
        },
        at(200),
    );
    assert_eq!(after_failure.capture_activity_through, Some(at(100)));
    assert_eq!(
        plan_activity_read(&after_failure, Some(at(200)), at(260)),
        ActivityRead::Query
    );
}

#[test]
fn refreshes_with_no_new_capture_never_query_the_database() {
    let mut stored = read_through(vec![sidecar_session("s", 100)], 100);
    let mut queries = 0;
    for tick in 1..=60 {
        let now = at(100 + tick * 60);
        let rows = match plan_activity_read(&stored, Some(at(100)), now) {
            ActivityRead::Query => {
                queries += 1;
                Vec::new()
            }
            ActivityRead::Empty => Vec::new(),
            ActivityRead::Keep(rows) => rows,
        };
        stored = stored.renewed(
            Readings {
                capture_activity: Some(rows),
                capture_activity_through: Some(at(100)),
                ..Readings::default()
            },
            now,
        );
    }
    assert_eq!(queries, 0);
}
