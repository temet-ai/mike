use super::evidence::{Span, Turn};
use super::test_steps::{accepted, at, turn};

fn span(finds_since: Option<i64>) -> Span {
    Span {
        session_id: 1,
        since: at(0),
        until: at(100),
        finds_since: finds_since.map(at),
    }
}

#[test]
fn answered_since_is_the_window_start_until_a_success_is_judged_in_the_window() {
    let corrected = Turn {
        reaction: Some("corrected".to_owned()),
        ..accepted(turn(1, 1..=9), 60)
    };
    let judged_before = accepted(turn(2, 10..=19), 49);
    let judged_at_the_start = accepted(turn(3, 20..=29), 50);
    let window = span(Some(50));
    assert_eq!(window.answered_since(&[]), Some(at(50)));
    let mut turns = vec![corrected, judged_before];
    assert_eq!(window.answered_since(&turns), Some(at(50)));
    turns.push(judged_at_the_start);
    assert_eq!(window.answered_since(&turns), None);
}

#[test]
fn answered_since_is_never_set_for_a_span_that_needs_all_its_steps() {
    assert_eq!(span(None).answered_since(&[turn(1, 1..=9)]), None);
}
