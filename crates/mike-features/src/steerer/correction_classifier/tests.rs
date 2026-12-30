use std::collections::BTreeMap;

use super::compose::{Reading, compose};
use super::injected::is_injected;
use super::questions::{CORRECTS, INTERJECTION_SET, KIND, KINDS, QUESTION_SET};
use super::state::state;
use super::{Asking, InterjectionContext, Message, refused_for_its_length};
use crate::analysis::exchange::{Closing, Exchange};
use crate::analysis::judge::evidence::TurnEvidence;
use crate::analysis::judge::jev::state::reply_state;
use crate::analysis::judge::jev::{Stop, TurnFacts};
use crate::llm::decisions::Answer;
use crate::llm::decisions::ours::prompt::stored_text;
use crate::llm::decisions::point::Asked;
use crate::wire::genuine::PromptAuthor;

fn answered(p: f64) -> Asked {
    Asked::answered(BTreeMap::from([(
        CORRECTS.to_owned(),
        Answer::Noul {
            noul: p,
            confidence: None,
        },
    )]))
}

#[test]
fn compose_at_or_above_the_correction_edge_is_a_correction() {
    assert_eq!(compose(&answered(0.5)).map(|c| c.kind), Some("correction"));
    assert_eq!(compose(&answered(0.95)).map(|c| c.kind), Some("correction"));
}

#[test]
fn compose_at_or_below_the_clarification_edge_is_a_clarification() {
    assert_eq!(
        compose(&answered(0.2)).map(|c| c.kind),
        Some("clarification")
    );
    assert_eq!(
        compose(&answered(0.05)).map(|c| c.kind),
        Some("clarification")
    );
}

#[test]
fn compose_between_the_edges_records_no_kind_so_the_keyword_kind_stands() {
    for p in [0.21, 0.3, 0.4, 0.49] {
        assert!(compose(&answered(p)).is_none(), "{p}");
    }
}

#[test]
fn mail_peer_and_channel_envelopes_are_injected_text() {
    assert!(is_injected("Mail from worker-2 (session abc): done"));
    assert!(is_injected(
        "  <channel source=\"mike\" kind=\"x\">hi</channel>"
    ));
    assert!(is_injected(
        "Another Claude session sent a message:\nstop that"
    ));
}

#[test]
fn a_message_wholly_of_system_reminder_blocks_is_injected_text() {
    assert!(is_injected(
        "<system-reminder>\nno, that is wrong\n</system-reminder>"
    ));
    assert!(is_injected(
        "<system-reminder id=\"a1\">x</system-reminder>\n<system-reminder>y</system-reminder>"
    ));
}

#[test]
fn an_operator_message_is_not_injected_text() {
    assert!(!is_injected("no, that is wrong"));
    assert!(!is_injected("The mail from Bob was wrong, fix it"));
    assert!(!is_injected(
        "<system-reminder>x</system-reminder>\nno, that is wrong"
    ));
    assert!(!is_injected("<system-reminder>unclosed"));
}

#[test]
fn compose_failed_ask_is_none_so_the_keyword_kind_stands() {
    assert!(compose(&Asked::failed_with("timeout")).is_none());
}

#[test]
fn json_scores_a_clarification_by_the_chance_it_is_not_a_correction() {
    let c = compose(&answered(0.1));
    let score = c.map(|c| c.json()["score"].as_f64().unwrap_or(-1.0));
    assert!((score.unwrap_or(-1.0) - 0.9).abs() < 1e-9);
}

fn answered_with(answer: &str) -> Exchange {
    Exchange {
        turn_id: 7,
        request: "fix the parser and add a test for it, then tell me what you changed".to_owned(),
        answer: Some(answer.to_owned()),
        ..Exchange::default()
    }
}

#[test]
fn state_has_the_whole_answer_the_message_is_about() {
    let answer = format!("The parser is fixed. {} All tests pass.", "z".repeat(9_000));
    let s = state("no, that is wrong", &answered_with(&answer));
    assert_eq!(s["assistant_turn_end"], answer);
    assert_eq!(s["operator_next_message"], "no, that is wrong");
}

#[test]
fn state_is_the_same_text_the_turn_judge_reads_for_the_same_reply() {
    let evidence = TurnEvidence {
        exchange: Some(answered_with("Done.")),
        ..TurnEvidence::default()
    };
    let request = "fix the parser and add a test for it, then tell me what you changed";
    let facts = TurnFacts {
        turn_id: 7,
        session_id: Some(1),
        asker: PromptAuthor::Person,
        request,
        closing: Closing::answered("Done."),
        tool_call_count: 2,
        tool_error_count: 0,
        next_message: Some("no, that is wrong"),
        stop: Stop::default(),
        evidence: &evidence,
    };
    let judged = facts
        .next_prompt()
        .map(|next| reply_state(&facts, &next))
        .unwrap_or_default();
    assert_eq!(judged, state("no, that is wrong", &answered_with("Done.")));
}

fn chosen(corrects: f64, kind: &str, probability: f64) -> Asked {
    Asked::answered(BTreeMap::from([
        (
            CORRECTS.to_owned(),
            Answer::Noul {
                noul: corrects,
                confidence: None,
            },
        ),
        (
            KIND.to_owned(),
            Answer::Choice {
                choice: kind.to_owned(),
                probabilities: BTreeMap::from([(kind.to_owned(), probability)]),
                confidence: None,
            },
        ),
    ]))
}

fn asking(interjection: Option<&InterjectionContext>, turn_id: i64) -> Asking {
    let exchange = Exchange {
        turn_id,
        ..Exchange::default()
    };
    let message = Message {
        session_db_id: 1,
        request_id: 2,
        operator_text: "why are you rerunning tests",
        exchange: &exchange,
        interjection,
    };
    Asking::of(&message, message.operator_text)
}

#[test]
fn an_interjection_asks_both_questions_in_one_set() {
    let context = InterjectionContext {
        stage: "temet-work started this session for mike#629 review (reviewer)".to_owned(),
    };
    let asked = asking(Some(&context), 7);
    assert_eq!(asked.set, INTERJECTION_SET);
    assert_eq!(
        asked.questions.keys().collect::<Vec<_>>(),
        vec![CORRECTS, KIND]
    );
    assert_eq!(asked.state["stage"], context.stage);
    assert!(
        asked.state.get("assistant_turn_end").is_none(),
        "a turn without a final answer shows none"
    );
}

#[test]
fn an_interjection_that_answers_no_known_turn_is_not_asked_whether_it_corrects_one() {
    let context = InterjectionContext {
        stage: "a review".to_owned(),
    };
    let asked = asking(Some(&context), 0);
    assert_eq!(asked.questions.keys().collect::<Vec<_>>(), vec![KIND]);
}

#[test]
fn an_interjection_is_refused_for_its_length_only_past_what_the_local_model_reads() {
    let context = InterjectionContext {
        stage: "a review".to_owned(),
    };
    let read = |answer_chars: usize| {
        let exchange = answered_with(&"z".repeat(answer_chars));
        let message = Message {
            session_db_id: 1,
            request_id: 2,
            operator_text: "why are you rerunning tests",
            exchange: &exchange,
            interjection: Some(&context),
        };
        let state = Asking::of(&message, message.operator_text).state;
        (
            stored_text(&state).chars().count(),
            refused_for_its_length(&message),
        )
    };
    let (with_one, _) = read(1);
    let fills_it = 28_000 - with_one + 1;
    assert_eq!(read(fills_it), (28_000, None));
    let (length, refusal) = read(fills_it + 1);
    assert_eq!(length, 28_001);
    let why = refusal.unwrap_or_default();
    assert!(
        why.contains("28001 characters") && why.contains("at most 28000"),
        "{why}"
    );
}

#[test]
fn a_message_in_a_persons_session_asks_the_one_question() {
    let asked = asking(None, 7);
    assert_eq!(asked.set, QUESTION_SET);
    assert_eq!(asked.questions.keys().collect::<Vec<_>>(), vec![CORRECTS]);
    assert!(asked.state.get("stage").is_none());
}

#[test]
fn reading_of_every_offered_kind_keeps_its_code_and_probability() {
    for (code, _) in KINDS {
        let kind = Reading::of(&chosen(0.5, code, 0.8)).interjection;
        assert_eq!(kind.map(|k| (k.code, k.probability)), Some((code, 0.8)));
    }
    assert!(
        Reading::of(&chosen(0.5, "something_else", 0.8))
            .interjection
            .is_none()
    );
}

#[test]
fn reading_between_the_correction_edges_still_keeps_the_interjection_kind() {
    let asked = chosen(0.4, "progress", 0.9);
    let reading = Reading::of(&asked);
    assert!(reading.ask.is_none());
    assert_eq!(reading.applied(), "passed");
    let composed = reading.json(&asked);
    assert_eq!(composed["score"], 0.4);
    assert_eq!(composed[KIND], "progress");
}

#[test]
fn reading_of_a_v1_answer_applies_and_records_what_it_did_before() {
    for (p, applied, score) in [
        (0.9, "warned", 0.9),
        (0.1, "passed", 0.9),
        (0.4, "none", 0.4),
    ] {
        let reading = Reading::of(&answered(p));
        assert_eq!(reading.applied(), applied, "{p}");
        assert!(reading.interjection.is_none());
        assert_eq!(reading.json(&answered(p))["score"], score, "{p}");
    }
}

#[test]
fn an_open_link_keeps_the_answer_and_acts_on_nothing_but_the_kind_of_an_interjection() {
    let asked = chosen(0.95, "stage_correction", 0.9);
    let held = Reading::of(&asked).held_while_open(true);
    assert_eq!(held.ask, None);
    assert_eq!(
        held.interjection.map(|kind| kind.code),
        Some("stage_correction")
    );
    assert_eq!(held.json(&asked)["score"], 0.95);
    for effect in held.effects(&asked, 12) {
        let is_held = effect.question_key == CORRECTS;
        assert_eq!(
            effect.overridden_by.is_some(),
            is_held,
            "{}",
            effect.question_key
        );
        assert_eq!(effect.effective.is_none(), is_held);
    }
    let settled = Reading::of(&asked).held_while_open(false);
    assert_eq!(settled.ask.map(|ask| ask.kind), Some("correction"));
}

#[test]
fn reading_of_a_failed_ask_is_empty_and_says_that_nobody_answers() {
    assert_eq!(
        Reading::of(&Asked::failed_with("timeout")),
        Reading {
            nobody_answers: true,
            ..Reading::default()
        }
    );
}
