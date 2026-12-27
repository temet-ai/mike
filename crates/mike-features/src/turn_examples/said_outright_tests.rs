use super::Outright::{Accepts, Rejects};
use super::{said_about, says};
use crate::turn_examples::Turn;
use crate::turn_examples::tests::turn;

const REPORTED: &str = "The parser is fixed.";
const ASKED: &str = "The parser is fixed.\n\nShall I push it?";

#[test]
fn explicit_words_say_what_the_person_thinks() {
    for message in ["thanks", "Perfect, thank you!", "looks good", "that works"] {
        assert_eq!(says(message, REPORTED), Some(Accepts), "{message}");
    }
    for message in [
        "still broken",
        "No, that's wrong. Use the other file",
        "that doesn’t work on my machine",
        "you forgot the tests",
        "not what I asked for",
        "it is still not working",
        "why did you rename it",
        "I didn't ask for a new page",
    ] {
        assert_eq!(says(message, REPORTED), Some(Rejects), "{message}");
    }
}

#[test]
fn a_go_ahead_counts_only_when_the_turn_asked() {
    for message in ["yes", "do it", "ok, go ahead"] {
        assert_eq!(says(message, ASKED), Some(Accepts), "{message}");
        assert_eq!(says(message, REPORTED), None, "{message}");
    }
}

#[test]
fn a_message_that_needs_reading_is_left_open() {
    for message in [
        "no",
        "okay?",
        "great, but the tests fail",
        "why is the build slow",
        "so i said yes to the other one",
        "now rename the parser",
        "wrong window, sorry",
        "that works. now push please",
        "the build is still broken on main since yesterday",
        "",
    ] {
        assert_eq!(says(message, ASKED), None, "{message:?}");
    }
}

fn replied(change: fn(&mut Turn)) -> Option<super::Outright> {
    let mut turn = turn(&[], REPORTED, Some("still broken"));
    if let Some(exchange) = turn.evidence.exchange.as_mut() {
        exchange.message_turn_id = Some(11);
    }
    change(&mut turn);
    said_about(&turn).map(|said| said.outright)
}

fn exchange(turn: &mut Turn) -> &mut crate::analysis::exchange::Exchange {
    turn.evidence.exchange.get_or_insert_default()
}

#[test]
fn a_reply_that_may_be_about_something_else_is_left_open() {
    assert_eq!(replied(|_| {}), Some(Rejects));
    assert_eq!(replied(|turn| exchange(turn).later_turns = 1), None);
    assert_eq!(replied(|turn| exchange(turn).is_open = true), None);
    assert_eq!(replied(|turn| exchange(turn).may_overlap = true), None);
    assert_eq!(replied(|turn| exchange(turn).message_by = None), None);
    assert_eq!(
        replied(|turn| exchange(turn).message_by = Some("launcher".to_owned())),
        None
    );
    assert_eq!(replied(|turn| turn.context.final_answer = None), None);
    assert_eq!(replied(|turn| turn.context.stopped.aborted = true), None);
}
