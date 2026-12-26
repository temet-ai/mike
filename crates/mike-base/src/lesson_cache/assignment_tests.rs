use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::{Assignment, SentBy, Slot, assign, assigned_over, chosen_again, chosen_over, take};

fn sent(attempt: u128) -> Assignment {
    Assignment {
        attempt: Uuid::from_u128(attempt),
        chance: 0.05,
    }
}

fn start() -> DateTime<Utc> {
    DateTime::<Utc>::UNIX_EPOCH
}

#[test]
fn take_gives_an_assignment_once() {
    let session = "assignment-once";
    assign(session, &[(1, sent(7)), (2, sent(7))]);
    assert_eq!(take(session, 1), SentBy::Decision(sent(7)));
    assert_eq!(take(session, 1), SentBy::Unclear);
    assert_eq!(take(session, 2), SentBy::Decision(sent(7)));
    assert_eq!(take("another-session", 2), SentBy::NoDecision);
}

#[test]
fn take_after_two_prompts_chose_the_same_lesson_gives_neither_attempt() {
    let session = "assignment-race";
    assign(session, &[(1, sent(7))]);
    chosen_again(session, [1]);
    assign(session, &[(1, sent(8))]);
    assert_eq!(take(session, 1), SentBy::Unclear, "the first request");
    assert_eq!(take(session, 1), SentBy::Unclear, "the second request");

    assign(session, &[(1, sent(9))]);
    assert_eq!(take(session, 1), SentBy::Decision(sent(9)));
}

#[test]
fn take_after_the_same_decision_was_sent_again_still_gives_it() {
    let session = "assignment-remembered";
    assign(session, &[(1, sent(7))]);
    chosen_again(session, [1]);
    assign(session, &[(1, sent(7))]);
    assert_eq!(take(session, 1), SentBy::Decision(sent(7)));
}

#[test]
fn take_of_a_lesson_chosen_again_without_a_decision_gives_nothing() {
    let session = "assignment-undecided";
    assign(session, &[(1, sent(7))]);
    chosen_again(session, [1, 2]);
    assert_eq!(take(session, 1), SentBy::Unclear);
}

#[test]
fn an_attempt_that_never_arrived_stops_standing_in_the_way_after_ten_minutes() {
    let first = Slot::of(sent(7), start());
    let soon = start() + Duration::minutes(9);
    let late = start() + Duration::minutes(10);
    assert_eq!(assigned_over(Some(first), sent(8), soon).given(), None);
    assert_eq!(
        assigned_over(Some(first), sent(8), late).given(),
        Some(sent(8))
    );
    assert!(chosen_over(first, soon).is_some_and(|slot| slot.given().is_none()));
    assert_eq!(chosen_over(first, late), None);
}
