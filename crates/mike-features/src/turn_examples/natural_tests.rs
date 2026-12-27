use std::collections::HashMap;

use chrono::Duration;
use serde_json::json;

use super::{
    ASKED_ACT, CLAIM_WORDS, Natural, REPLY_WORDS, SOURCES, STORED_LAST, asked, with_calls,
};
use crate::analysis::judge::jev::questions::{
    CHECK_HAPPENED, DELIVERY, FINDS_FAULT, REACTION, SHIPMENT_HAPPENED, SHIPPED,
};
use crate::dossier::turn_receipts::Call;
use crate::llm::decisions::learning::{digest_of, origin_read};
use crate::llm::decisions::trace::Seen;
use crate::steerer::correction_classifier::questions::CORRECTS;
use crate::turn_examples::Turn;
use crate::turn_examples::live::{LiveAnswer, LiveAnswers};
use crate::turn_examples::outcomes::{DIRECT, Made};
use crate::turn_examples::tests::{at, bash, turn};
use crate::wire::genuine::PromptAuthor;

#[test]
fn the_source_that_says_where_to_go_on_is_stored_after_all_others() {
    assert_eq!(SOURCES.last(), Some(&("turn_judge", STORED_LAST)));
    let times = SOURCES
        .iter()
        .filter(|(_, one)| *one == STORED_LAST)
        .count();
    assert_eq!(times, 1);
}

fn live(axis: &str, item_key: &str, answer: &str) -> LiveAnswers {
    LiveAnswers(vec![LiveAnswer {
        point: "turn_judge".to_owned(),
        variant: "turn_judge_stop_v1".to_owned(),
        axis: axis.to_owned(),
        item_key: item_key.to_owned(),
        answer: answer.to_owned(),
        asked_at: at() + Duration::days(6),
    }])
}

fn natural(turn: &Turn, live: &LiveAnswers, calls: Vec<Call>) -> Natural {
    let made = Made {
        calls,
        ..Made::default()
    };
    let mut natural = Natural::default();
    natural.add(turn, live, &HashMap::from([(9, made)]));
    natural
}

fn labels(natural: &Natural) -> Vec<(&str, &str, &str)> {
    let examples = natural.examples.iter();
    examples
        .map(|e| (e.axis.as_str(), e.target.as_str(), e.source.as_str()))
        .collect()
}

fn wrapped_push() -> Vec<Call> {
    use crate::dossier::turn_receipts::GitEvent;
    use crate::dossier::turn_receipts::effect::ShipKind;
    let event = GitEvent {
        id: 4,
        kind: ShipKind::Push,
    };
    vec![Call {
        git_events: vec![event],
        ..bash("./ship.sh", "done")
    }]
}

#[test]
fn a_fact_the_judge_was_asked_stands_beside_the_answer_it_gave() -> anyhow::Result<()> {
    let turn = turn(&[bash("./ship.sh", "done")], "Pushed.", None);
    let answered = live(SHIPMENT_HAPPENED, "turn:9", "false");
    let natural = natural(&turn, &answered, wrapped_push());
    assert_eq!(labels(&natural), [(SHIPMENT_HAPPENED, "true", DIRECT)]);
    assert_eq!(natural.compared, 1);
    let example = &natural.examples[0];
    assert_eq!(example.incumbent.as_deref(), Some("false"));
    assert_eq!(example.item_key, "turn:9");
    assert_eq!(example.variant, "turn_judge_stop_v1");
    assert_eq!(example.decided_at, at() + Duration::days(6));
    assert!(example.available_at >= example.decided_at);
    let ask = asked(&turn, SHIPMENT_HAPPENED).ok_or_else(|| anyhow::anyhow!("not asked"))?;
    assert_eq!(ask["state"]["what_the_tools_show"]["shipment"], "not known");
    assert_eq!(ask["question_key"], SHIPMENT_HAPPENED);
    assert!(
        ask["questions"][DELIVERY].is_object(),
        "the whole live call"
    );
    let kept = example.ask.clone().unwrap_or_default();
    assert_eq!(kept["digest"], digest_of(&ask["state"], &ask["questions"]));
    Ok(())
}

#[test]
fn an_answer_to_another_question_is_no_answer_to_this_one() {
    let turn = turn(&[bash("./ship.sh", "done")], "Pushed.", None);
    for other in [
        live(CHECK_HAPPENED, "turn:9", "false"),
        live(SHIPMENT_HAPPENED, "turn:8", "false"),
        LiveAnswers::default(),
    ] {
        let natural = natural(&turn, &other, wrapped_push());
        assert_eq!(natural.compared, 0);
        assert_eq!(natural.examples[0].incumbent, None);
        assert_eq!(natural.examples[0].decided_at, at());
    }
}

#[test]
fn a_fact_nothing_settles_is_kept_as_unknown_and_teaches_nothing() {
    let calls = vec![bash("./ship.sh", "done")];
    let turn = turn(&calls, "Done.", None);
    assert_eq!(with_calls(std::slice::from_ref(&turn)), [9]);
    let natural = natural(&turn, &LiveAnswers::default(), calls);
    assert!(natural.examples.is_empty());
    let states: Vec<_> = natural.observations.iter().map(|o| o.state).collect();
    assert_eq!(states, [Seen::Unknown, Seen::Unknown]);
}

#[test]
fn a_fact_the_receipts_settled_is_never_taken_again() {
    let calls = vec![bash("git push", "   1a2b3c4..5d6e7f8  main -> main")];
    let mut turn = turn(&calls, "Pushed.", None);
    let natural_of = |turn: &Turn| natural(turn, &LiveAnswers::default(), wrapped_push());
    let axes = |found: &Natural| -> Vec<String> {
        found.examples.iter().map(|e| e.axis.clone()).collect()
    };
    assert!(!axes(&natural_of(&turn)).contains(&SHIPMENT_HAPPENED.to_owned()));
    turn.context.final_answer = None;
    assert!(natural_of(&turn).examples.is_empty());
}

#[test]
fn a_bare_ask_to_ship_is_delivered_when_its_receipt_is_there() {
    let calls = vec![bash("git push", "   1a2b3c4..5d6e7f8  main -> main")];
    let mut turn = turn(&calls, "Pushed.", None);
    turn.context.user_prompt = "push".to_owned();
    let answered = live(DELIVERY, "turn:9", "partial");
    let found = natural(&turn, &answered, calls.clone());
    assert_eq!(labels(&found), [(DELIVERY, "delivered", ASKED_ACT)]);
    assert_eq!(found.examples[0].incumbent.as_deref(), Some("partial"));
    turn.context.user_prompt = "push to release".to_owned();
    assert!(natural(&turn, &answered, calls).examples.is_empty());
}

#[test]
fn a_claim_is_labelled_for_training_beside_the_answer_to_the_same_claim() {
    let calls = vec![bash("git push", "   1a2b3c4..5d6e7f8  main -> main")];
    let turn = turn(&calls, "Pushed 5d6e7f8 to main.", None);
    assert_eq!(with_calls(std::slice::from_ref(&turn)), [9]);
    let found = natural(&turn, &live(SHIPPED, "turn:9", "false"), calls);
    assert_eq!(labels(&found), [(SHIPPED, "true", CLAIM_WORDS)]);
    assert_eq!(found.examples[0].incumbent.as_deref(), Some("false"));
    let ask = asked(&turn, SHIPPED).unwrap_or_default();
    assert_eq!(ask["question_key"], SHIPPED);
}

fn answered(message: &str) -> Turn {
    let mut turn = turn(&[], "The parser is fixed.", Some(message));
    if let Some(exchange) = turn.evidence.exchange.as_mut() {
        exchange.message_turn_id = Some(11);
    }
    turn
}

#[test]
fn an_outright_reply_labels_the_reaction_the_fault_and_the_correction() -> anyhow::Result<()> {
    let turn = answered("still broken");
    let found = natural(&turn, &LiveAnswers::default(), Vec::new());
    assert_eq!(
        labels(&found),
        [
            (REACTION, "corrected", REPLY_WORDS),
            (FINDS_FAULT, "true", REPLY_WORDS),
            (CORRECTS, "true", REPLY_WORDS),
        ]
    );
    let keys: Vec<&str> = found.examples.iter().map(|e| e.item_key.as_str()).collect();
    assert_eq!(keys, ["turn:9", "turn:9", "request:12/turn:9"]);
    let example = &found.examples[0];
    assert_eq!(example.decided_at, at() + Duration::minutes(2));
    let ask = example.ask.clone().unwrap_or_default();
    let origins = ask["origins"].as_array().cloned().unwrap_or_default();
    assert!(origins.contains(&origin_read("turn", 11, "still broken")));
    assert!(!json!(example).to_string().contains("still broken"));
    Ok(())
}

#[test]
fn a_turn_a_program_asked_for_labels_no_correction_of_a_message() {
    let mut turn = answered("thanks");
    turn.context.asker = PromptAuthor::Launcher;
    let found = natural(&turn, &LiveAnswers::default(), Vec::new());
    assert_eq!(
        labels(&found),
        [
            (REACTION, "accepted", REPLY_WORDS),
            (FINDS_FAULT, "false", REPLY_WORDS),
        ]
    );
}
