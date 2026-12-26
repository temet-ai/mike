use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use super::{ANSWERS_TURN, SURE_AT, acted_on, by_the_text, questions, state, turns_shown};
use crate::analysis::exchange::Exchange;
use crate::llm::decisions::{Answer, Question};
use crate::store::persistence::reply_links::{EARLIER, LATER, Link, NEITHER, TYPED_AHEAD, ToAsk};

fn asked(open_because: Option<&str>, seconds_after: Option<f32>) -> ToAsk {
    ToAsk {
        link: Link {
            message_id: 30,
            session_id: 1,
            later_turn_id: Some(12),
            earlier_turn_id: Some(11),
            read_as: Some(LATER.to_owned()),
            is_quoted: false,
            open_because: open_because.map(str::to_owned),
            seconds_after,
        },
        fitted_as: None,
        is_asked: false,
        text: "and make it blue".to_owned(),
    }
}

fn exchanges() -> HashMap<i64, Exchange> {
    [(11, "split the importer"), (12, "build the page")]
        .into_iter()
        .map(|(turn_id, request)| {
            let exchange = Exchange {
                turn_id,
                request: request.to_owned(),
                answer: Some(format!("Done: {request}.")),
                ..Exchange::default()
            };
            (turn_id, exchange)
        })
        .collect()
}

#[test]
fn a_link_names_both_turns_and_the_ones_shown_before_them() {
    let link = asked(None, Some(240.0)).link;
    let mut shown = exchanges();
    if let Some(earlier) = shown.get_mut(&11) {
        earlier.earlier_turn_id = Some(6);
        earlier.earlier_request = Some("look at the importer".to_owned());
    }
    assert_eq!(turns_shown(&link, &shown), vec![6, 11, 12]);
    shown.remove(&12);
    assert_eq!(turns_shown(&link, &shown), vec![6, 11]);
}

#[test]
fn both_exchanges_are_shown_whole_and_no_option_is_named_as_the_likely_one() {
    let shown = state(&asked(None, Some(240.0)), &exchanges());
    assert_eq!(
        shown["the_later_exchange"]["operator_request"],
        "build the page"
    );
    assert_eq!(
        shown["the_earlier_exchange"]["assistant_turn_end"],
        "Done: split the importer."
    );
    assert_eq!(
        shown["how_it_came"],
        "It arrived 4 minutes after the last answer."
    );
    let everything = format!("{shown}{}", serde_json::json!(questions()));
    for hint in ["default", "usually", "likely", "read_as"] {
        assert!(!everything.contains(hint), "{hint}");
    }
}

#[test]
fn a_message_typed_ahead_says_that_the_last_answer_may_not_have_been_read() {
    let shown = state(&asked(Some(TYPED_AHEAD), Some(0.4)), &exchanges());
    let how = shown["how_it_came"].as_str().unwrap_or_default();
    assert!(how.contains("may have written it before reading"), "{how}");
}

#[test]
fn an_exchange_that_was_not_captured_is_missing_and_not_empty() {
    let shown = state(&asked(None, None), &HashMap::new());
    assert_eq!(shown["the_later_exchange"], Value::Null);
}

#[test]
fn the_question_offers_both_exchanges_and_neither() {
    let offered: Vec<String> = match questions().remove(ANSWERS_TURN) {
        Some(Question::Choice { criteria, .. }) => criteria.into_keys().collect(),
        _ => Vec::new(),
    };
    assert_eq!(offered, [NEITHER, EARLIER, LATER]);
}

#[test]
fn the_order_of_the_messages_is_sure_only_while_nothing_speaks_against_it() {
    let share = |open: Option<&str>| match by_the_text(&asked(open, None).link)
        .answers
        .remove(ANSWERS_TURN)
    {
        Some(Answer::Choice {
            choice,
            probabilities,
            ..
        }) => (choice.clone(), probabilities.get(&choice).copied()),
        _ => (String::new(), None),
    };
    assert_eq!(share(None), (LATER.to_owned(), Some(1.0)));
    assert_eq!(share(Some(TYPED_AHEAD)), (LATER.to_owned(), None));
}

#[test]
fn an_answer_links_a_message_only_from_its_cut_off_on() {
    let at = |share: f64| {
        acted_on(&BTreeMap::from([(
            ANSWERS_TURN.to_owned(),
            Answer::Choice {
                choice: EARLIER.to_owned(),
                probabilities: BTreeMap::from([(EARLIER.to_owned(), share)]),
                confidence: None,
            },
        )]))
    };
    assert_eq!(at(SURE_AT).as_deref(), Some(EARLIER));
    assert_eq!(at(SURE_AT - 0.01), None);
}
