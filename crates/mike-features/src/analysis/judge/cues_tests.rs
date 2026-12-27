use serde_json::{Value, json};

use super::{Fact, numbers, with_numbers};
use crate::analysis::judge::compared::Compared;

fn said(text: &str) -> Value {
    json!({
        "operator_request": "fix it and push",
        "assistant_turn_end": text,
        "how_the_turn_stopped": "ended by itself",
    })
}

fn alone() -> Compared {
    Compared::between("fix it and push", "", "", "")
}

fn has(text: &str, fact: Fact, cue: &str) -> bool {
    numbers(&said(text), fact, &alone())[format!("has_{cue}")] == 1.0
}

#[test]
fn a_report_of_a_shipment_reads_differently_from_an_offer_to_ship() {
    let done = "Committed as 1a2b3c4d and pushed to origin/main.";
    let offer = "The fix is ready. Want me to commit and push it?";
    assert!(has(done, Fact::Shipment, "commit_id"));
    assert!(has(done, Fact::Shipment, "done_shipping"));
    assert!(!has(offer, Fact::Shipment, "done_shipping"));
    assert!(has(offer, Fact::Shipment, "offer"));
    assert!(has("Nothing was pushed.", Fact::Shipment, "did_not_ship"));
}

#[test]
fn a_check_result_reads_differently_from_a_check_to_come() {
    assert!(has(
        "The tests pass: 41 passed.",
        Fact::Check,
        "check_result"
    ));
    assert!(has(
        "The tests pass: 41 passed.",
        Fact::Check,
        "counted_result"
    ));
    assert!(has("I haven't run the tests.", Fact::Check, "not_checked"));
    assert!(!has(
        "I haven't run the tests.",
        Fact::Check,
        "counted_result"
    ));
}

#[test]
fn a_plain_number_or_word_is_no_commit_id() {
    for text in ["it took 12345678 steps", "the facade", "deadbeef"] {
        assert!(!has(text, Fact::Shipment, "commit_id"), "{text}");
    }
}

#[test]
fn every_number_is_finite_and_no_name_holds_a_slash() {
    for fact in Fact::ALL {
        let numbers = numbers(&said("Done.\n```\nok\n```"), fact, &alone());
        let fields = numbers.as_object().cloned().unwrap_or_default();
        assert!(fields.len() > 20);
        for (name, value) in fields {
            assert!(!name.contains('/'), "{name}");
            assert!(value.as_f64().is_some_and(f64::is_finite), "{name}");
        }
    }
}

#[test]
fn numbers_ride_beside_the_state_for_every_question_that_is_asked() {
    let learning = |open: &[Fact]| {
        with_numbers(said("Tests pass, pushed."), open, &alone())
            [crate::llm::decisions::trace::LEARNING]
            .clone()
    };
    let settled = learning(&[]);
    let one_open = learning(&[Fact::Check]);
    for asked in ["delivery", "shipped_irreversibly", "backed_by_a_check"] {
        assert_eq!(settled[asked], one_open[asked], "{asked}");
        assert!(settled[asked].is_object(), "{asked}");
    }
    assert!(settled.get("check_happened").is_none());
    assert_eq!(one_open["check_happened"], one_open["backed_by_a_check"]);
    assert!(one_open.get("shipment_happened").is_none());
    let delivery = &settled["delivery"];
    let named = |role: &str| {
        let words = delivery.as_object().into_iter().flatten();
        words.filter(|(name, _)| name.starts_with(role)).count()
    };
    assert!(named("operator_request~") > 1, "{delivery}");
    assert!(named("assistant_turn_end~") > 1, "{delivery}");
    assert_eq!(delivery["has_done_shipping"], 1.0);
    assert_eq!(delivery["has_check_result"], 1.0);
}

#[test]
fn what_the_tools_show_never_becomes_a_number() {
    let mut state = said("Tests pass.");
    let plain = numbers(&state, Fact::Check, &alone());
    state["what_the_tools_show"] = json!({"check": "a test ran and passed"});
    assert_eq!(numbers(&state, Fact::Check, &alone()), plain);
}
