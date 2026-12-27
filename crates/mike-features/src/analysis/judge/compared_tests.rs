use serde_json::{Map, Value};

use super::{Compared, turns_behind};
use crate::analysis::exchange::{Closing, Exchange};
use crate::analysis::judge::cues::Fact::{self, Check, Shipment};
use crate::analysis::judge::evidence::TurnEvidence;
use crate::analysis::judge::jev::{Stop, TurnFacts};
use crate::wire::genuine::PromptAuthor;

const PUSHED: &str = "Pushed 5d6e7f8 to main as #1152.";

fn between(request: &str, closing: &str, before: &str, fact: Fact) -> Map<String, Value> {
    Compared::between(request, closing, "", before).numbers(fact)
}

fn holds(numbers: &Map<String, Value>, name: &str) -> bool {
    let value = numbers.get(name).and_then(Value::as_f64);
    assert!(value.is_some(), "no number {name}");
    value > Some(0.0)
}

#[test]
fn an_id_first_shown_at_the_end_differs_from_one_that_was_asked_about() {
    let made = between("push it", PUSHED, "", Shipment);
    assert!(holds(&made, "commit_first_seen") && holds(&made, "change_first_seen"));
    assert!(holds(&made, "shipping_done_with_new_evidence"));

    let looked_up = between("is 5d6e7f8 in #1152?", PUSHED, "", Shipment);
    assert!(holds(&looked_up, "commit_asked_about") && holds(&looked_up, "request_only_asks"));
    assert!(!holds(&looked_up, "commit_first_seen"));
    assert!(holds(&looked_up, "shipping_done_with_old_evidence"));

    let told_again = between("anything else?", PUSHED, PUSHED, Shipment);
    assert!(holds(&told_again, "commit_seen_before") && holds(&told_again, "shipping_done_again"));
    assert!(!holds(&told_again, "shipping_newly_done"));
    assert_eq!(told_again["closing_words_repeated"], 1.0);
}

#[test]
fn what_the_turn_before_planned_and_this_one_did_is_told_apart() {
    let kept = between(
        "go on",
        PUSHED,
        "I'll push it once the build passes.",
        Shipment,
    );
    assert!(holds(&kept, "shipping_planned_before") && holds(&kept, "shipping_done_as_planned"));
    let ruled_out = between("fix it but do not push", "Fixed it.", "", Shipment);
    assert!(holds(&ruled_out, "shipping_ruled_out"));
    assert!(!holds(&ruled_out, "shipping_done"));
}

#[test]
fn a_new_result_counts_as_evidence_and_a_queue_that_was_read_does_not() {
    let ran = between("fix it", "41 tests passed.", "40 tests passed.", Check);
    assert!(holds(&ran, "result_first_seen") && holds(&ran, "checking_done_with_new_evidence"));
    let repeated = between("and now?", "41 tests passed.", "41 tests passed.", Check);
    assert!(holds(&repeated, "checking_done_with_old_evidence"));
    assert!(!holds(&repeated, "checking_done_with_new_evidence"));
    let read = between("check the queue", "I checked the queue: 3 wait.", "", Check);
    assert!(holds(&read, "checking_looked_up") && !holds(&read, "checking_done"));
}

#[test]
fn the_order_of_a_check_and_a_shipment_is_kept() {
    let first = between("ship it", "41 tests passed. Pushed 5d6e7f8.", "", Shipment);
    assert!(holds(&first, "check_told_before_shipping"));
    let after = between("ship it", "Pushed 5d6e7f8. 41 tests passed.", "", Shipment);
    assert!(holds(&after, "check_told_after_shipping"));
}

#[test]
fn what_the_request_named_and_the_answer_left_out_is_counted() {
    let numbers = between("fix cues.rs and #12", "Fixed `cues.rs`.", "", Shipment);
    assert!(holds(&numbers, "name_asked_about") && holds(&numbers, "change_left_out"));
    assert!(!holds(&numbers, "name_left_out"));
}

#[test]
fn every_number_is_finite_and_no_text_becomes_a_name() {
    let request = "fix zebra_stripes in v3.4.5 for #1152";
    let texts = [request, PUSHED, ""];
    let expected: Vec<String> = between("", "", "", Shipment).keys().cloned().collect();
    for closing in texts {
        let found = between(request, closing, PUSHED, Shipment);
        assert!(found.keys().eq(expected.iter()), "{closing}");
        assert!(
            found
                .values()
                .all(|one| one.as_f64().is_some_and(f64::is_finite))
        );
        assert!(
            found
                .keys()
                .all(|name| !name.contains(|c: char| c == '/' || c.is_ascii_digit()))
        );
    }
}

fn exchange() -> Exchange {
    Exchange {
        turn_id: 9,
        earlier_turn_id: Some(7),
        earlier_request: Some("commit it".to_owned()),
        before_turn_id: Some(8),
        answer_before: Some(PUSHED.to_owned()),
        ..Exchange::default()
    }
}

fn read<T>(evidence: &TurnEvidence, read: impl Fn(&TurnFacts<'_>) -> T) -> T {
    read(&TurnFacts {
        turn_id: 9,
        session_id: Some(3),
        asker: PromptAuthor::Person,
        request: "<system-reminder>release 9f8e7d6</system-reminder>go on",
        closing: Closing::answered(PUSHED),
        tool_call_count: 1,
        tool_error_count: 0,
        next_message: Some("no, revert 9f8e7d6"),
        stop: Stop::default(),
        evidence,
    })
}

#[test]
fn only_typed_words_and_final_replies_from_before_the_stop_are_compared() {
    let mut evidence = TurnEvidence {
        exchange: Some(exchange()),
        ..TurnEvidence::default()
    };
    let numbers =
        |evidence: &TurnEvidence| read(evidence, |facts| Compared::of(facts).numbers(Shipment));
    let compared = numbers(&evidence);
    assert!(holds(&compared, "commit_seen_before"));
    assert!(holds(&compared, "shipping_asked_for_earlier"));
    assert!(!holds(&compared, "commit_left_out"));
    assert_eq!(read(&evidence, turns_behind), [7, 8]);

    if let Some(exchange) = evidence.exchange.as_mut() {
        exchange.later_turns = 1;
        exchange.later_turn_id = Some(10);
        exchange.later_answer = Some("Reverted 9f8e7d6.".to_owned());
        exchange.message_turn_id = Some(11);
    }
    assert_eq!(numbers(&evidence), compared);
    assert_eq!(read(&evidence, turns_behind), [7, 8]);

    let nothing_before = TurnEvidence::default();
    let without = numbers(&nothing_before);
    assert!(!holds(&without, "has_closing_before") && holds(&without, "commit_first_seen"));
    assert!(read(&nothing_before, turns_behind).is_empty());
}
