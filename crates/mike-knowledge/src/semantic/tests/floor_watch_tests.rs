use std::time::{Duration, Instant};

use chrono::Utc;

use super::*;

const KEY: &str = "embedder-a";

#[test]
fn answer_without_a_read_asks_for_one() {
    let watch = FloorWatch::default();
    assert_eq!(watch.answer(KEY, None, Instant::now()), FloorAnswer::Read);
}

#[test]
fn answer_after_a_read_reuses_it_on_every_later_tick() {
    let now = Instant::now();
    let mut watch = FloorWatch::default();
    let two_days_ago = Some(Utc::now() - chrono::Duration::days(2));
    watch.remember(KEY, true, two_days_ago, now);
    for minutes in [5_u64, 60, 600] {
        let later = now + Duration::from_secs(minutes * 60);
        assert_eq!(watch.answer(KEY, None, later), FloorAnswer::Known(false));
    }
}

#[test]
fn answer_turns_due_as_time_passes_without_a_new_read() {
    let now = Instant::now();
    let mut watch = FloorWatch::default();
    let eight_days_ago = Some(Utc::now() - chrono::Duration::days(8));
    watch.remember(KEY, true, eight_days_ago, now);
    assert_eq!(watch.answer(KEY, None, now), FloorAnswer::Known(true));
}

#[test]
fn answer_after_a_recent_attempt_is_not_due_without_a_read() {
    let watch = FloorWatch::default();
    let an_hour_ago = Some(Utc::now() - chrono::Duration::hours(1));
    assert_eq!(
        watch.answer(KEY, an_hour_ago, Instant::now()),
        FloorAnswer::Known(false)
    );
}

#[test]
fn answer_for_another_embedder_asks_for_a_read() {
    let now = Instant::now();
    let mut watch = FloorWatch::default();
    watch.remember(KEY, true, Some(Utc::now()), now);
    assert_eq!(watch.answer("embedder-b", None, now), FloorAnswer::Read);
}

#[test]
fn answer_past_the_backstop_or_after_forget_asks_for_a_read() {
    let now = Instant::now();
    let mut watch = FloorWatch::default();
    watch.remember(KEY, true, Some(Utc::now()), now);
    let past = now + FLOOR_BACKSTOP + Duration::from_secs(1);
    assert_eq!(watch.answer(KEY, None, past), FloorAnswer::Read);
    watch.forget();
    assert_eq!(watch.answer(KEY, None, now), FloorAnswer::Read);
}
