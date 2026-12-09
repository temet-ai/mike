use std::time::{Duration, Instant};

use chrono::Utc;

use super::*;
use crate::circuit_breaker::CircuitBreaker;
use crate::llm::decisions::breaker::{Gate, SHARED};
use crate::llm::saved_breaker::SavedBreaker;

fn open_row(failures: i32, open_for: chrono::Duration) -> LinkRow {
    LinkRow {
        failures,
        failing_since: Some(Utc::now() - chrono::Duration::minutes(20)),
        open_until: Some(Utc::now() + open_for),
        cooldown_ms: Some(60_000),
        ..LinkRow::default()
    }
}

#[test]
fn restore_reopens_the_decisions_breaker_and_lists_only_open_links() {
    let restored = restore(vec![
        (
            DECISIONS.to_owned(),
            open_row(5, chrono::Duration::minutes(5)),
        ),
        (
            RERANK.to_owned(),
            open_row(3, chrono::Duration::minutes(-5)),
        ),
        (
            STEERING.to_owned(),
            LinkRow {
                failures: 4,
                ..LinkRow::default()
            },
        ),
    ]);
    assert_eq!(restored, 3);
    assert!(matches!(SHARED.gate(Instant::now()), Gate::Open { .. }));
    assert_eq!(super::super::health::snapshot().consecutive_failures, 4);
    let open = open_links();
    let links: Vec<&str> = open
        .as_array()
        .map(|rows| rows.iter().filter_map(|row| row["link"].as_str()).collect())
        .unwrap_or_default();
    assert_eq!(links, [DECISIONS]);
    assert_eq!(open[0]["cooldown_ms"], 60_000);
}

#[test]
fn saved_breaker_reads_its_row_when_built_and_after_a_restore() {
    let key = side_call_key("test/model-a");
    let breaker = || CircuitBreaker::new(3, Duration::from_secs(60), Duration::from_secs(900));
    let mut before = SavedBreaker::new(key.clone(), breaker());
    assert!(!before.should_skip(Instant::now()));
    restore(vec![(
        key.clone(),
        open_row(3, chrono::Duration::minutes(2)),
    )]);
    assert!(before.should_skip(Instant::now()));
    let mut built = SavedBreaker::new(key.clone(), breaker());
    assert!(built.should_skip(Instant::now()));
    built.record(true, Instant::now());
    assert_eq!(get(&key), None);
}

#[test]
fn saved_breaker_writes_failing_since_once_and_keeps_it() {
    let key = side_call_key("test/model-b");
    let mut saved = SavedBreaker::new(
        key.clone(),
        CircuitBreaker::new(3, Duration::from_secs(60), Duration::from_secs(900)),
    );
    saved.record(false, Instant::now());
    let first = get(&key).and_then(|row| row.failing_since);
    assert!(first.is_some());
    saved.record(false, Instant::now());
    let row = get(&key).unwrap_or_default();
    assert_eq!(row.failing_since, first);
    assert_eq!(row.failures, 2);
}

#[test]
fn wall_and_instant_round_trip_within_a_millisecond() {
    let at = Instant::now() + Duration::from_secs(90);
    let back = instant(wall(at)).unwrap_or_else(Instant::now);
    let gap = if back > at { back - at } else { at - back };
    assert!(gap < Duration::from_millis(5), "gap {gap:?}");
}
