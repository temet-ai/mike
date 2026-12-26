use std::time::Duration;

use chrono::Utc;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::worker::{until, watch, watch_for_answer};
use crate::change_feed::ChangeFeed;
use crate::store::models::RowChangedTable;

#[test]
fn until_with_nothing_armed_waits_for_a_registration() {
    assert_eq!(until(None, Utc::now()), Duration::from_secs(600));
}

#[test]
fn until_a_future_condition_wakes_when_it_starts() {
    let now = Utc::now();
    let at = now + chrono::Duration::seconds(90);
    assert_eq!(until(Some(at), now), Duration::from_secs(90));
}

#[test]
fn until_a_far_condition_is_capped_by_the_backstop() {
    let now = Utc::now();
    let at = now + chrono::Duration::hours(5);
    assert_eq!(until(Some(at), now), Duration::from_secs(600));
}

#[test]
fn until_a_past_time_looks_again_at_once() {
    let now = Utc::now();
    assert_eq!(
        until(Some(now - chrono::Duration::seconds(5)), now),
        Duration::ZERO
    );
}

fn changed(table: RowChangedTable) -> (ChangeFeed, u64) {
    let feed = ChangeFeed::new();
    let since = feed.generation();
    feed.record(table, None);
    (feed, since)
}

#[tokio::test(start_paused = true)]
async fn watch_turn_end_reported_looks_again_at_once() {
    let (feed, since) = changed(RowChangedTable::SessionTurnEnds);
    let began = Instant::now();
    assert!(watch(&feed, since, &CancellationToken::new()).await);
    assert_eq!(began.elapsed(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn watch_other_change_keeps_ten_seconds_between_passes() {
    let (feed, since) = changed(RowChangedTable::Requests);
    let began = Instant::now();
    assert!(watch(&feed, since, &CancellationToken::new()).await);
    let waited = began.elapsed();
    assert!(waited >= Duration::from_secs(10) && waited < Duration::from_secs(11));
}

#[tokio::test(start_paused = true)]
async fn watch_for_answer_stored_request_looks_again_at_once() {
    let (feed, since) = changed(RowChangedTable::Requests);
    let began = Instant::now();
    assert!(watch_for_answer(&feed, since, &CancellationToken::new()).await);
    assert_eq!(began.elapsed(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn watch_for_answer_none_stored_looks_again_after_ten_seconds() {
    let feed = ChangeFeed::new();
    let began = Instant::now();
    assert!(watch_for_answer(&feed, feed.generation(), &CancellationToken::new()).await);
    let waited = began.elapsed();
    assert!(waited >= Duration::from_secs(10) && waited < Duration::from_secs(11));
}
