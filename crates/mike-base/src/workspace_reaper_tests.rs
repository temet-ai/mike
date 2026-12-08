use std::time::Instant;

use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::{HeldCandidates, LAPSE_RECHECK};
use crate::change_feed::{ChangeFeed, spawn_change_feed_for_tests};
use crate::session_state::EndReason;
use crate::store::models::{ProxyEvent, RowChangedTable};
use crate::store::persistence::workspace::ReapCandidate;

fn candidate(session_id: i64, pid: Option<i32>, lapsed: bool) -> ReapCandidate {
    ReapCandidate {
        session_id,
        pid,
        lapsed,
    }
}

fn fed_feed() -> (
    ChangeFeed,
    tokio::sync::broadcast::Sender<ProxyEvent>,
    TaskTracker,
) {
    let feed = ChangeFeed::new();
    let (events, rx) = tokio::sync::broadcast::channel(16);
    let tracker = TaskTracker::new();
    spawn_change_feed_for_tests(&feed, None, rx, CancellationToken::new(), &tracker);
    (feed, events, tracker)
}

#[tokio::test]
async fn needs_read_nothing_moved_within_backstop_false() {
    let (feed, _events, _tracker) = fed_feed();
    let mut held = HeldCandidates::default();
    let start = Instant::now();
    assert!(held.needs_read(&feed, start), "the first tick reads");

    held.replace(
        vec![candidate(1, Some(42), false)],
        feed.generation(),
        start,
    );
    for minutes in [2_u64, 4, 30, 59] {
        let now = start + std::time::Duration::from_secs(minutes * 60);
        assert!(
            !held.needs_read(&feed, now),
            "nothing moved after {minutes} min, so no read"
        );
    }
}

#[tokio::test]
async fn needs_read_registration_change_or_backstop_true() {
    let (feed, _events, _tracker) = fed_feed();
    let mut held = HeldCandidates::default();
    let start = Instant::now();
    held.replace(Vec::new(), feed.generation(), start);

    feed.record(RowChangedTable::MailboxMessages, None);
    assert!(!held.needs_read(&feed, start), "other tables do not count");

    feed.record(RowChangedTable::WorkspaceSessionRegistrations, None);
    assert!(held.needs_read(&feed, start), "a registration moved");

    held.replace(Vec::new(), feed.generation(), start);
    assert!(!held.needs_read(&feed, start));
    assert!(
        held.needs_read(&feed, start + LAPSE_RECHECK),
        "lapse backstop"
    );
}

#[test]
fn needs_read_feed_not_fed_true() {
    let feed = ChangeFeed::new();
    let mut held = HeldCandidates::default();
    let now = Instant::now();
    held.replace(Vec::new(), feed.generation(), now);
    assert!(held.needs_read(&feed, now));
}

#[test]
fn dead_lapsed_or_gone_process_named_and_forgotten() {
    let mut held = HeldCandidates::default();
    held.replace(
        vec![
            candidate(3, Some(10), false),
            candidate(1, None, true),
            candidate(2, Some(11), false),
            candidate(4, None, false),
        ],
        0,
        Instant::now(),
    );
    let dead = held.dead(|pid| pid != 10);
    assert_eq!(
        dead,
        vec![(1, EndReason::LeaseLapsed), (3, EndReason::ReapedDeadPid)]
    );

    held.forget(&dead);
    assert_eq!(held.dead(|_| false), vec![(2, EndReason::ReapedDeadPid)]);
}

#[cfg(unix)]
#[test]
fn is_process_alive_true_for_own_pid() {
    assert!(super::is_process_alive(std::process::id() as i32));
}

#[cfg(unix)]
#[test]
fn is_process_alive_false_for_an_unused_pid() {
    assert!(!super::is_process_alive(i32::MAX - 1));
}
