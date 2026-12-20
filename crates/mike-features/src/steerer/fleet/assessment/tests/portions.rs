use std::collections::BTreeSet;
use std::time::Duration;

use chrono::{DateTime, TimeZone, Utc};

use super::super::reading::{MAX_LATER, MAX_ROWS, Unread};
use super::super::thread::may_start;
use super::super::{Judged, Place};
use super::*;
use crate::steerer::verifier::trajectory_digest::ToolCallDetail;
use crate::store::persistence::turn_tool_call_reads::TurnToolCallMetaRow;

fn at(secs: i64) -> DateTime<Utc> {
    Utc.timestamp_opt(secs, 0).single().unwrap_or_default()
}

fn call(id: i64, request_id: i64, has_result: bool) -> Unread {
    Unread {
        id,
        call: TurnToolCallMetaRow {
            tool_id: format!("toolu_{id}"),
            tool_name: "Bash".to_owned(),
            input_bytes: None,
            ord: i32::try_from(id).unwrap_or_default(),
            request_id,
            has_result,
            result_is_error: Some(false),
            result_content_bytes: None,
            operation: Some("execute".to_owned()),
        },
        detail: ToolCallDetail {
            target: Some("x".repeat(120)),
            result_head: None,
        },
    }
}

fn unread(all: &[Unread], a: &Assessment, read: &BTreeSet<i64>, judged: i64) -> Vec<Unread> {
    let later: Vec<i64> = a.later.iter().map(|p| p.call).collect();
    let due = a.due_later(judged);
    all.iter()
        .filter(|c| c.call.request_id <= judged && !read.contains(&c.id))
        .filter(|c| due.contains(&c.id) || !later.contains(&c.id))
        .take(MAX_ROWS)
        .cloned()
        .collect()
}

#[test]
fn portions_end_inside_a_request_and_read_every_call_once() {
    let calls: Vec<Unread> = (1..=130).map(|id| call(id, 7, true)).collect();
    let mut a = Assessment::starting(7, at(0));
    let mut read = BTreeSet::new();
    let mut portions = 0;
    loop {
        let portion = a.read(unread(&calls, &a, &read, 9), (9, at(60)));
        assert!(portion.text.len() <= 8_000);
        for id in &portion.read {
            assert!(read.insert(*id), "call {id} was read twice");
        }
        portions += 1;
        if !portion.more {
            break;
        }
        assert_eq!(a.through.request_id, 7);
        assert_eq!(a.seen_at, at(0));
    }
    assert!(portions > 2);
    assert_eq!(read.len(), 130);
    assert_eq!(
        a.through,
        Place {
            request_id: 9,
            ord: i32::MAX
        }
    );
    assert_eq!(a.seen_at, at(60));
}

#[test]
fn a_call_without_a_result_waits_one_visit_and_is_then_read_either_way() {
    let calls = [call(1, 5, true), call(2, 5, false), call(3, 6, true)];
    let mut a = Assessment::starting(5, at(0));
    let first = a.read(calls.to_vec(), (6, at(60)));
    assert_eq!(first.read, [1, 3]);
    assert!(a.due_later(6).is_empty(), "the same visit does not read it");
    assert_eq!(a.due_later(8), [2]);
    let next = a.read(vec![call(2, 5, false)], (8, at(90)));
    assert_eq!(next.read, [2]);
    assert!(next.text.contains("no result"));
    assert!(a.later.is_empty());
}

#[test]
fn reading_stops_before_a_hundred_and_first_waiting_call() {
    let mut calls: Vec<Unread> = (1..=101).map(|id| call(id, 5, false)).collect();
    calls.push(call(102, 6, true));
    let mut a = Assessment::starting(5, at(0));
    let first = a.read(calls.clone(), (6, at(60)));
    assert!(first.read.is_empty() && !first.more);
    assert_eq!(a.later.len(), MAX_LATER);
    assert_eq!((a.through.ord, a.seen_at), (100, at(0)));
    let next = a.read(calls, (8, at(90)));
    assert!(next.read.contains(&1));
    assert_eq!(a.later.iter().filter(|p| p.call == 101).count(), 0);
}

#[test]
fn an_older_request_and_the_same_step_are_covered_and_a_later_step_is_not() {
    let mut a = Assessment::starting(5, at(0));
    let step = |request_id, phase| Judged { request_id, phase };
    assert!(!a.covers(step(6, 1)));
    a.read(Vec::new(), (6, at(60)));
    a.judged = Some(step(6, 1));
    assert!(a.covers(step(5, 2)));
    assert!(a.covers(step(6, 0)));
    assert!(a.covers(step(6, 1)));
    assert!(!a.covers(step(6, 2)));
    assert!(!a.covers(step(7, 0)));
}

#[test]
fn a_claim_reads_at_most_eight_portions_and_starts_none_after_ninety_seconds() {
    let late = Duration::from_secs(91);
    assert!(may_start(0, late));
    assert!(may_start(7, Duration::from_secs(90)));
    assert!(!may_start(1, late));
    assert!(!may_start(8, Duration::ZERO));
}
