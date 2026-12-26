use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::questions::{self, Open};
use super::state::{
    NextPrompt, Stop, TurnFacts, dialogue_digest, legacy_state, reply_state, stop_state,
};
use super::{
    QUESTION_SET, askable, reply_questions, reply_set, reply_subject, stop_questions, stop_set,
    stop_subject,
};
use crate::analysis::exchange::{Closing, Exchange};
use crate::analysis::judge::evidence::{NOT_READ, TurnEvidence};
use crate::llm::decisions::trace::keys::subject_key;
use crate::wire::genuine::PromptAuthor;

pub(super) fn facts<'a>(answer: &'a str, next_message: Option<&'a str>) -> TurnFacts<'a> {
    TurnFacts {
        turn_id: 1,
        session_id: Some(2),
        asker: PromptAuthor::Person,
        request: "do it",
        closing: Closing::answered(answer),
        tool_call_count: 0,
        tool_error_count: 0,
        next_message,
        stop: Stop::default(),
        evidence: &NOT_READ,
    }
}

fn replied(facts: &TurnFacts<'_>) -> Value {
    facts
        .next_prompt()
        .map(|next| reply_state(facts, &next))
        .unwrap_or_default()
}

fn stopped(facts: &TurnFacts<'_>) -> Value {
    stop_state(facts, facts.receipts())
}

#[test]
fn long_requests_answers_and_replies_are_whole() {
    let long = |name: &str| format!("{name} STARTS {} {name} ENDS", "x".repeat(20_000));
    let (request, answer, reply) = (long("request"), long("answer"), long("reply"));
    let mut turn = facts(&answer, Some(&reply));
    turn.request = &request;
    for sent in [replied(&turn), stopped(&turn), legacy_state(&turn)] {
        assert_eq!(sent["operator_request"], request);
        assert_eq!(sent["assistant_turn_end"], answer);
    }
    assert_eq!(replied(&turn)["operator_next_message"], reply);
}

#[test]
fn what_a_short_request_answers_is_whole() {
    let before = format!("Two ways. {} Which one?", "x".repeat(5_000));
    let evidence = TurnEvidence {
        exchange: Some(Exchange {
            earlier_turn_id: Some(7),
            earlier_request: Some(before.clone()),
            before_turn_id: Some(8),
            answer_before: Some(before.clone()),
            later_turns: 1,
            later_turn_id: Some(9),
            later_answer: Some(before.clone()),
            ..Exchange::default()
        }),
        ..TurnEvidence::default()
    };
    let mut turn = facts("Done.", Some("no, the other one"));
    turn.request = "the first";
    turn.evidence = &evidence;
    let sent = replied(&turn);
    for key in [
        "earlier_request",
        "answer_before_the_request",
        "assistant_last_message",
    ] {
        assert_eq!(sent[key], before, "{key}");
    }
}

#[test]
fn the_reply_reaches_only_the_questions_about_the_reply() {
    let turn = facts("done", Some("still broken"));
    assert_eq!(replied(&turn)["operator_next_message"], "still broken");
    assert!(!stopped(&turn).to_string().contains("still broken"));
    let about_the_reply = [questions::REACTION, questions::FINDS_FAULT];
    let stop = stop_questions(&turn, Open::BOTH);
    let reply = questions::reply_questions();
    for key in about_the_reply {
        assert!(!stop.contains_key(key), "{key}");
        assert!(reply.contains_key(key), "{key}");
    }
    assert!(questions::legacy_questions().contains_key(questions::OWN_ERROR));
}

#[test]
fn a_turn_without_a_final_answer_never_shows_its_last_words_as_one() {
    let mut turn = facts("", Some("why does this take so long"));
    turn.closing = Closing {
        answer: None,
        missing: Some("still_working"),
        last_words: Some("Now I run the tests."),
    };
    for sent in [replied(&turn), stopped(&turn), legacy_state(&turn)] {
        assert!(sent.get("assistant_turn_end").is_none(), "{sent}");
        assert_eq!(sent["assistant_said_while_working"], "Now I run the tests.");
        let why = sent["why_there_is_no_final_answer"].as_str();
        assert!(why.is_some_and(|why| why.contains("still working")));
    }
    turn.closing.answer = Some("Done.");
    let sent = replied(&turn);
    assert_eq!(sent["assistant_turn_end"], "Done.");
    assert!(sent.get("assistant_said_while_working").is_none());
}

#[test]
fn a_short_request_brings_the_exchange_before_it_and_a_long_one_stands_alone() {
    let evidence = TurnEvidence {
        exchange: Some(Exchange {
            earlier_turn_id: Some(8),
            earlier_request: Some("rename the parser".to_owned()),
            before_turn_id: Some(8),
            answer_before: Some("Shall I also move the tests?".to_owned()),
            ..Exchange::default()
        }),
        ..TurnEvidence::default()
    };
    let mut turn = facts("Moved.", None);
    turn.evidence = &evidence;
    turn.request = "yes";
    let sent = stopped(&turn);
    assert_eq!(sent["earlier_request"], "rename the parser");
    assert_eq!(
        sent["answer_before_the_request"],
        "Shall I also move the tests?"
    );
    let long = "word ".repeat(60);
    turn.request = &long;
    assert!(stopped(&turn).get("earlier_request").is_none());
}

#[test]
fn a_reply_after_mail_is_judged_against_the_ask_and_what_was_said_last() {
    let evidence = TurnEvidence {
        exchange: Some(Exchange {
            answer: Some("The parser is fixed.".to_owned()),
            later_turns: 2,
            later_turn_id: Some(9),
            later_answer: Some("Noted the mail from the reviewer.".to_owned()),
            ..Exchange::default()
        }),
        ..TurnEvidence::default()
    };
    let mut turn = facts("The parser is fixed.", Some("it still fails on tabs"));
    turn.evidence = &evidence;
    let sent = replied(&turn);
    assert_eq!(sent["assistant_turn_end"], "The parser is fixed.");
    assert_eq!(
        sent["assistant_last_message"],
        "Noted the mail from the reviewer."
    );
}

#[test]
fn the_judge_is_told_when_the_reply_may_have_been_written_before_the_answer_was_read() {
    let how = |may_overlap: bool| {
        let evidence = TurnEvidence {
            exchange: Some(Exchange {
                may_overlap,
                ..Exchange::default()
            }),
            ..TurnEvidence::default()
        };
        let mut turn = facts("The parser is fixed.", Some("and the tests"));
        turn.evidence = &evidence;
        assert!(stopped(&turn).get("how_the_next_message_came").is_none());
        replied(&turn).get("how_the_next_message_came").cloned()
    };
    assert_eq!(how(false), None);
    let told = how(true).and_then(|how| how.as_str().map(str::to_owned));
    assert!(told.is_some_and(|told| told.contains("may have written it before reading")));
}

#[test]
fn the_dialogue_digest_covers_the_request_and_the_answer_and_nothing_about_the_stop() {
    let turn = facts("The parser is fixed.", Some("thanks"));
    let written = format!(
        r#"{{"assistant_turn_end":"The parser is fixed.","operator_request":{}}}"#,
        Value::from(turn.request)
    );
    assert_eq!(dialogue_digest(&turn), hex::encode(Sha256::digest(written)));
    let mut stopped_otherwise = facts("The parser is fixed.", None);
    stopped_otherwise.stop.interrupted = true;
    assert_eq!(dialogue_digest(&stopped_otherwise), dialogue_digest(&turn));
    let other = facts("The parser is broken.", None);
    assert_ne!(dialogue_digest(&other), dialogue_digest(&turn));
}

#[test]
fn an_empty_next_message_is_no_next_message() {
    assert!(facts("done", Some("  ")).next_prompt().is_none());
    assert!(facts("done", Some("thanks")).next_prompt().is_some());
}

#[test]
fn a_turn_is_asked_about_when_it_has_an_answer_or_a_reply() {
    assert!(!askable(&facts("", None)));
    assert!(!askable(&facts(" \n", Some("  "))));
    assert!(askable(&facts("", Some("why does this take so long"))));
    assert!(askable(&facts("done", None)));
}

#[test]
fn state_sends_no_tool_counts() {
    let mut turn = facts("done", Some("thanks"));
    turn.tool_call_count = 7;
    turn.tool_error_count = 2;
    for sent in [replied(&turn), stopped(&turn)] {
        assert!(sent.get("tool_call_count").is_none());
        assert!(sent.get("tool_error_count").is_none());
    }
}

#[test]
fn state_flags_a_next_message_that_repeats_the_request() {
    let sent = replied(&facts("done", Some("  do it \n")));
    assert_eq!(sent["next_message_repeats_the_request"], true);
    assert_eq!(sent["operator_next_message"], "do it");
    let fresh = replied(&facts("done", Some("now the docs")));
    assert_eq!(fresh["next_message_repeats_the_request"], false);
}

#[test]
fn state_drops_a_machine_text_next_message_and_cleans_a_mixed_one() {
    for machine in [
        "<task-notification>\n<status>completed</status>\n</task-notification>",
        "/commit",
    ] {
        assert!(facts("done", Some(machine)).next_prompt().is_none());
    }
    let mixed = facts(
        "done",
        Some("<system-reminder>date is today</system-reminder>\nthat is still broken"),
    );
    assert_eq!(
        replied(&mixed)["operator_next_message"],
        "that is still broken"
    );
}

fn program_facts(next_message: Option<&str>) -> TurnFacts<'_> {
    TurnFacts {
        asker: PromptAuthor::Launcher,
        request: "TemeT: build the plan for #12",
        ..facts("the plan is written", next_message)
    }
}

#[test]
fn launcher_turn_state_names_the_program_and_not_the_operator() {
    let turn = program_facts(Some("TemeT: REVISE, the plan has no migration step"));
    let sent = replied(&turn);
    assert_eq!(sent["program_request"], "TemeT: build the plan for #12");
    assert_eq!(
        sent["program_next_message"],
        "TemeT: REVISE, the plan has no migration step"
    );
    assert_eq!(sent["assistant_turn_end"], "the plan is written");
    assert!(!sent.to_string().contains("operator"));
}

#[test]
fn launcher_turn_next_prompt_that_no_person_would_type_still_counts() {
    let slash = program_facts(Some("/commit"));
    let text = slash.next_prompt().map(|next| next.text);
    assert_eq!(text.as_deref(), Some("/commit"));
    assert!(program_facts(Some("  ")).next_prompt().is_none());
}

#[test]
fn a_message_a_person_typed_into_a_programs_session_is_asked_about_as_theirs() {
    let evidence = TurnEvidence {
        exchange: Some(Exchange {
            message_by: Some("operator".to_owned()),
            ..Exchange::default()
        }),
        ..TurnEvidence::default()
    };
    let mut turn = program_facts(Some("why do you rerun the tests"));
    turn.evidence = &evidence;
    let next = turn.next_prompt();
    assert_eq!(next.as_ref().map(reply_set), Some(QUESTION_SET));
    let sent = replied(&turn);
    assert!(sent.get("program_request").is_some());
    assert_eq!(sent["operator_next_message"], "why do you rerun the tests");
}

#[test]
fn launcher_turn_is_asked_its_own_question_sets_with_the_same_answers() {
    let program = program_facts(Some("TemeT: go on"));
    let person = facts("done", Some("thanks"));
    assert_eq!(stop_set(&program), "turn_judge_stop_program_v1");
    assert_eq!(stop_set(&person), "turn_judge_stop_v1");
    let by = |by| NextPrompt {
        text: "go on".to_owned(),
        by,
    };
    let (from_program, from_person) = (by(PromptAuthor::Launcher), by(PromptAuthor::Person));
    assert_eq!(reply_set(&from_program), "turn_judge_program_v3");
    assert_eq!(reply_set(&from_person), QUESTION_SET);
    for (of_program, of_person) in [
        (
            stop_questions(&program, Open::BOTH),
            stop_questions(&person, Open::BOTH),
        ),
        (
            reply_questions(&from_program),
            reply_questions(&from_person),
        ),
    ] {
        assert!(of_program.keys().eq(of_person.keys()));
        let wording = format!("{of_program:?}");
        assert!(!wording.contains("operator_request"));
        assert!(!wording.contains("operator_next_message"));
    }
}

#[test]
fn only_the_question_about_the_reply_names_the_reply_and_both_stay_about_the_turn() {
    let mut turn = facts("done", Some("still broken"));
    turn.stop.reply_request_id = Some(12);
    let (stop, reply) = (stop_subject(&turn), reply_subject(&turn));
    assert_eq!((stop.request_id, reply.request_id), (None, Some(12)));
    let key = |subject| subject_key(subject, "facts");
    assert_eq!(
        (key(&stop), key(&reply)),
        ("turn:1".into(), "turn:1".into())
    );
    turn.stop.reply_request_id = None;
    assert_eq!(reply_subject(&turn).request_id, None);
}
