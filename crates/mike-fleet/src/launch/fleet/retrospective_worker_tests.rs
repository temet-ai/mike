use super::QueueGate;
use crate::change_feed::{ChangeFeed, spawn_change_feed};
use crate::store::models::proxy_event::RowChangedTable;

fn fed_feed() -> ChangeFeed {
    let feed = ChangeFeed::default();
    let (_tx, rx) = tokio::sync::broadcast::channel(4);
    spawn_change_feed(
        &feed,
        None,
        rx,
        tokio_util::sync::CancellationToken::new(),
        &tokio_util::task::TaskTracker::new(),
    );
    feed
}

#[tokio::test]
async fn the_first_tick_reads_the_queue() {
    let feed = fed_feed();
    assert!(QueueGate::default().due(&feed));
}

#[tokio::test]
async fn an_empty_queue_is_not_read_again_while_fleets_are_unchanged() {
    let feed = fed_feed();
    let mut gate = QueueGate::default();
    gate.read(feed.generation(), false);
    assert!(!gate.due(&feed));
    feed.record(RowChangedTable::LaunchLaunches, None);
    feed.record(RowChangedTable::Requests, None);
    assert!(
        !gate.due(&feed),
        "a launch or unrelated write must not re-read the retrospective queue"
    );
}

#[tokio::test]
async fn a_fleet_change_reads_the_queue_again() {
    let feed = fed_feed();
    let mut gate = QueueGate::default();
    gate.read(feed.generation(), false);
    feed.record(RowChangedTable::LaunchFleets, None);
    assert!(gate.due(&feed));
}

#[tokio::test]
async fn a_fleet_change_during_the_read_is_not_lost() {
    let feed = fed_feed();
    let mut gate = QueueGate::default();
    let before = feed.generation();
    feed.record(RowChangedTable::LaunchFleets, None);
    gate.read(before, false);
    assert!(gate.due(&feed));
}

#[tokio::test]
async fn a_resync_reads_the_queue_again() {
    let feed = fed_feed();
    let mut gate = QueueGate::default();
    gate.read(feed.generation(), false);
    feed.resync();
    assert!(gate.due(&feed));
}

#[tokio::test]
async fn a_queue_with_jobs_is_read_every_tick() {
    let feed = fed_feed();
    let mut gate = QueueGate::default();
    gate.read(feed.generation(), true);
    assert!(gate.due(&feed));
}

#[tokio::test]
async fn a_failed_read_is_retried() {
    let feed = fed_feed();
    let mut gate = QueueGate::default();
    gate.read(feed.generation(), false);
    gate.retry();
    assert!(gate.due(&feed));
}

#[test]
fn without_a_change_feed_the_queue_is_read_every_tick() {
    let feed = ChangeFeed::default();
    let mut gate = QueueGate::default();
    gate.read(feed.generation(), false);
    assert!(gate.due(&feed));
}
