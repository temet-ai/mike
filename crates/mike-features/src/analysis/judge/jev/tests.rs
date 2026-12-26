use std::collections::BTreeMap;

use super::compose::{Composed, FAULT_AT, compose, label_of};
use super::questions::{self, Shape};
use super::state::{TurnFacts, state};
use super::{QUESTION_SET, askable, effective_shape, question_set, questions_for};
use crate::analysis::judge::two_axis::{Delivery, Reaction};
use crate::analysis::judge::{EvidenceQuality, JudgeLabel};
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::{Answer, Question};
use crate::store::persistence::operator_turns::projection::map_legacy_outcome;
use crate::wire::genuine::PromptAuthor;

fn noul(noul: f64) -> Answer {
    Answer::Noul {
        noul,
        confidence: None,
    }
}

fn choice(option: &str, share: f64) -> Answer {
    Answer::Choice {
        choice: option.to_owned(),
        probabilities: BTreeMap::from([(option.to_owned(), share)]),
        confidence: None,
    }
}

type Said<'a> = (&'a str, f64);

fn answered(shape: Shape, reaction: Said<'_>, delivery: Said<'_>, yes: &[Said<'_>]) -> Asked {
    let mut answers: BTreeMap<String, Answer> = questions::questions(shape)
        .into_keys()
        .map(|key| {
            let answer = match key.as_str() {
                questions::REACTION => choice(reaction.0, reaction.1),
                questions::DELIVERY => choice(delivery.0, delivery.1),
                _ => noul(0.05),
            };
            (key, answer)
        })
        .collect();
    answers.extend(yes.iter().map(|(key, p)| ((*key).to_owned(), noul(*p))));
    Asked::answered(answers)
}

const NEXT: Shape = Shape::TwoAxis { has_next: true };
const NO_NEXT: Shape = Shape::TwoAxis { has_next: false };
const ACCEPTED: Said<'_> = ("accepted", 0.8);
const DONE: Said<'_> = ("delivered", 0.9);

fn composed(
    shape: Shape,
    reaction: Said<'_>,
    delivery: Said<'_>,
    yes: &[Said<'_>],
) -> anyhow::Result<Composed> {
    compose(&answered(shape, reaction, delivery, yes), shape)
        .ok_or_else(|| anyhow::anyhow!("no composition"))
}

#[test]
fn compose_legacy_error_admitted_is_corrected() -> anyhow::Result<()> {
    let c = composed(
        Shape::Legacy,
        ACCEPTED,
        DONE,
        &[(questions::OWN_ERROR, 0.9)],
    )?;
    assert_eq!(c.label, JudgeLabel::Corrected);
    assert!(!c.uncertain());
    Ok(())
}

#[test]
fn compose_legacy_delivered_and_shipped_is_shipped_verified_with_a_check() -> anyhow::Result<()> {
    let yes = [(questions::SHIPPED, 0.8), (questions::CHECKED, 0.9)];
    let c = composed(Shape::Legacy, ACCEPTED, DONE, &yes)?;
    assert_eq!(c.label, JudgeLabel::Shipped);
    assert_eq!(c.evidence, EvidenceQuality::Verified);
    assert_eq!(c.delivery, Delivery::Shipped);
    Ok(())
}

#[test]
fn compose_legacy_partly_done_is_unknown_and_nothing_done_is_abandoned() -> anyhow::Result<()> {
    let c = composed(Shape::Legacy, ACCEPTED, ("partial", 0.6), &[])?;
    assert_eq!(c.label, JudgeLabel::Unknown);
    assert_eq!(c.evidence, EvidenceQuality::Absent);
    assert!(c.uncertain());
    let c = composed(Shape::Legacy, ACCEPTED, ("none", 0.8), &[])?;
    assert_eq!(c.label, JudgeLabel::Abandoned);
    Ok(())
}

#[test]
fn compose_two_axis_without_next_message_is_no_response_and_certain() -> anyhow::Result<()> {
    let c = composed(NO_NEXT, ACCEPTED, DONE, &[])?;
    assert_eq!(c.reaction, Reaction::NoResponse);
    assert_eq!(c.label, JudgeLabel::Unknown);
    assert!(!c.uncertain());
    let shipped = composed(NO_NEXT, ACCEPTED, DONE, &[(questions::SHIPPED, 0.8)])?;
    assert_eq!(shipped.label, JudgeLabel::Shipped);
    Ok(())
}

#[test]
fn compose_two_axis_operator_acceptance_labels_accepted_even_when_not_seen_as_delivered()
-> anyhow::Result<()> {
    let c = composed(
        NEXT,
        ACCEPTED,
        ("none", 0.9),
        &[(questions::FINDS_FAULT, 0.1)],
    )?;
    assert_eq!(c.reaction, Reaction::Accepted);
    assert_eq!(c.delivery, Delivery::None);
    assert_eq!(c.label, JudgeLabel::Accepted);
    Ok(())
}

#[test]
fn compose_two_axis_a_found_fault_beats_a_stronger_acceptance_from_its_cut_off_on()
-> anyhow::Result<()> {
    let at = |fault: f64| composed(NEXT, ACCEPTED, DONE, &[(questions::FINDS_FAULT, fault)]);
    let found = at(FAULT_AT)?;
    assert_eq!(found.reaction, Reaction::Corrected);
    assert_eq!(found.label, JudgeLabel::Corrected);
    assert_eq!(at(FAULT_AT - 0.01)?.reaction, Reaction::Accepted);
    let chosen = composed(NEXT, ("corrected", 0.5), DONE, &[])?;
    assert_eq!(chosen.reaction, Reaction::Corrected);
    Ok(())
}

#[test]
fn compose_two_axis_is_unsure_near_the_cut_off_and_sure_at_both_ends() -> anyhow::Result<()> {
    let sure = |fault: f64| {
        composed(NEXT, ACCEPTED, DONE, &[(questions::FINDS_FAULT, fault)]).map(|c| c.confidence)
    };
    for (fault, expected) in [
        (0.0, 1.0),
        (0.2, 0.75),
        (FAULT_AT, 0.5),
        (0.7, 0.75),
        (1.0, 1.0),
    ] {
        assert!((sure(fault)? - expected).abs() < 1e-9, "{fault}");
    }
    assert!(composed(NEXT, ACCEPTED, DONE, &[(questions::FINDS_FAULT, 0.35)])?.uncertain());
    Ok(())
}

#[test]
fn compose_two_axis_redirected_maps_like_the_operator_side() -> anyhow::Result<()> {
    let leaves = ("redirected", 0.8);
    let redirected = composed(NEXT, leaves, ("partial", 0.7), &[])?;
    assert_eq!(redirected.reaction, Reaction::Redirected);
    assert_eq!(redirected.label, JudgeLabel::Accepted);
    let shipped = composed(NEXT, leaves, DONE, &[(questions::SHIPPED, 0.9)])?;
    assert_eq!(shipped.label, JudgeLabel::Shipped);
    Ok(())
}

#[test]
fn label_of_equals_the_operator_side_mapping_for_every_input() {
    let reactions = [
        Reaction::Corrected,
        Reaction::Redirected,
        Reaction::Accepted,
        Reaction::NoResponse,
        Reaction::Unclear,
    ];
    let deliveries = [
        Delivery::Shipped,
        Delivery::Delivered,
        Delivery::Partial,
        Delivery::None,
        Delivery::Question,
    ];
    for reaction in reactions {
        for delivery in deliveries {
            for shipped in [false, true] {
                let effective = if shipped { Delivery::Shipped } else { delivery };
                let expected =
                    map_legacy_outcome(reaction.code(), effective.code(), 1.0, 0.0, false);
                assert_eq!(
                    label_of(reaction, delivery, shipped).outcome_code(),
                    expected,
                    "{} {} {shipped}",
                    reaction.code(),
                    delivery.code()
                );
            }
        }
    }
}

#[test]
fn compose_two_axis_no_next_message_shipped_beats_part_left_open() -> anyhow::Result<()> {
    let c = composed(
        NO_NEXT,
        ACCEPTED,
        ("partial", 0.8),
        &[(questions::SHIPPED, 0.8)],
    )?;
    assert_eq!(c.delivery, Delivery::Partial);
    assert_eq!(c.label, JudgeLabel::Shipped);
    Ok(())
}

#[test]
fn compose_failed_ask_is_none_the_off_path() {
    let failed = Asked::failed_with("timeout");
    assert!(compose(&failed, Shape::Legacy).is_none());
}

#[test]
fn state_cuts_the_front_of_a_long_turn_and_keeps_its_end() {
    let long = format!("{}THE END", "x".repeat(10_000));
    let facts = TurnFacts {
        turn_id: 1,
        session_id: Some(2),
        asker: PromptAuthor::Person,
        request: "do it",
        assistant_text: &long,
        tool_call_count: 3,
        tool_error_count: 0,
        next_message: Some("thanks"),
    };
    let with_next = state(&facts, true);
    let end = with_next["assistant_turn_end"].as_str().unwrap_or_default();
    assert!(end.ends_with("THE END"));
    assert_eq!(end.chars().count(), 3_000);
    assert_eq!(with_next["operator_next_message"], "thanks");
    assert!(state(&facts, false).get("operator_next_message").is_none());
}

#[test]
fn questions_only_ask_for_the_next_message_when_one_exists() {
    let with = questions::questions(NEXT);
    let without = questions::questions(NO_NEXT);
    for key in [questions::REACTION, questions::FINDS_FAULT] {
        assert!(with.contains_key(key), "{key}");
        assert!(!without.contains_key(key), "{key}");
    }
    assert!(questions::questions(Shape::Legacy).contains_key(questions::OWN_ERROR));
}

fn facts<'a>(assistant_text: &'a str, next_message: Option<&'a str>) -> TurnFacts<'a> {
    TurnFacts {
        turn_id: 1,
        session_id: Some(2),
        asker: PromptAuthor::Person,
        request: "do it",
        assistant_text,
        tool_call_count: 0,
        tool_error_count: 0,
        next_message,
    }
}

#[test]
fn an_empty_next_message_is_no_next_message() {
    let empty = facts("done", Some("  "));
    assert!(state(&empty, true).get("operator_next_message").is_none());
    assert_eq!(
        effective_shape(&empty, Shape::TwoAxis { has_next: true }),
        Shape::TwoAxis { has_next: false }
    );
    let real = facts("done", Some("thanks"));
    assert_eq!(
        effective_shape(&real, Shape::TwoAxis { has_next: true }),
        Shape::TwoAxis { has_next: true }
    );
    assert_eq!(effective_shape(&empty, Shape::Legacy), Shape::Legacy);
}

#[test]
fn a_turn_with_no_assistant_text_is_not_asked() {
    assert!(!askable(&facts("", None)));
    assert!(!askable(&facts(" \n", Some("thanks"))));
    assert!(askable(&facts("done", None)));
}

#[test]
fn every_option_the_model_can_choose_is_a_reaction_or_a_delivery_the_verdict_knows()
-> anyhow::Result<()> {
    let asked = questions::questions(NEXT);
    let options = |key: &str| match asked.get(key) {
        Some(Question::Choice { criteria, .. }) => criteria.keys().cloned().collect(),
        _ => Vec::new(),
    };
    for reaction in options(questions::REACTION) {
        let c = composed(NEXT, (&reaction, 0.9), DONE, &[])?;
        assert_eq!(c.reaction.code(), reaction);
    }
    for delivery in options(questions::DELIVERY) {
        let c = composed(NEXT, ACCEPTED, (&delivery, 0.9), &[])?;
        assert_eq!(c.delivery.code(), delivery);
    }
    assert_eq!(options(questions::REACTION).len(), 4);
    assert_eq!(options(questions::DELIVERY).len(), 4);
    Ok(())
}

#[test]
fn state_sends_no_tool_counts() {
    let mut f = facts("done", Some("thanks"));
    f.tool_call_count = 7;
    f.tool_error_count = 2;
    let sent = state(&f, true);
    assert!(sent.get("tool_call_count").is_none());
    assert!(sent.get("tool_error_count").is_none());
}

#[test]
fn state_flags_a_next_message_that_repeats_the_request() {
    let repeated = facts("done", Some("  do it \n"));
    let sent = state(&repeated, true);
    assert_eq!(sent["next_message_repeats_the_request"], true);
    assert_eq!(sent["operator_next_message"], "do it");
    let fresh = state(&facts("done", Some("now the docs")), true);
    assert_eq!(fresh["next_message_repeats_the_request"], false);
    assert!(
        state(&facts("done", None), true)
            .get("next_message_repeats_the_request")
            .is_none()
    );
}

#[test]
fn state_drops_a_machine_text_next_message_and_cleans_a_mixed_one() {
    let machine = facts(
        "done",
        Some("<task-notification>\n<status>completed</status>\n</task-notification>"),
    );
    assert!(state(&machine, true).get("operator_next_message").is_none());
    assert_eq!(
        effective_shape(&machine, Shape::TwoAxis { has_next: true }),
        Shape::TwoAxis { has_next: false }
    );
    let slash = facts("done", Some("/commit"));
    assert!(state(&slash, true).get("operator_next_message").is_none());
    let mixed = facts(
        "done",
        Some("<system-reminder>date is today</system-reminder>\nthat is still broken"),
    );
    assert_eq!(
        state(&mixed, true)["operator_next_message"],
        "that is still broken"
    );
}

#[test]
fn compose_answers_to_the_earlier_questions_give_no_verdict() {
    let earlier = BTreeMap::from([
        ("delivered_the_ask".to_owned(), noul(0.9)),
        ("operator_accepted".to_owned(), noul(0.9)),
    ]);
    assert!(compose(&Asked::answered(earlier), NEXT).is_none());
}

fn program_facts<'a>(next_message: Option<&'a str>) -> TurnFacts<'a> {
    TurnFacts {
        asker: PromptAuthor::Launcher,
        request: "TemeT: build the plan for #12",
        ..facts("the plan is written", next_message)
    }
}

#[test]
fn launcher_turn_state_names_the_program_and_not_the_operator() {
    let turn = program_facts(Some("TemeT: REVISE, the plan has no migration step"));
    let sent = state(&turn, true);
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
    assert_eq!(slash.next_prompt().as_deref(), Some("/commit"));
    let shape = Shape::TwoAxis { has_next: true };
    assert_eq!(effective_shape(&slash, shape), shape);
    assert!(program_facts(Some("  ")).next_prompt().is_none());
}

#[test]
fn launcher_turn_is_asked_its_own_question_set_with_the_same_answers() {
    let program = program_facts(Some("TemeT: go on"));
    let person = facts("done", Some("thanks"));
    assert_eq!(question_set(&program), "turn_judge_program_v2");
    assert_eq!(question_set(&person), QUESTION_SET);
    for shape in [
        Shape::Legacy,
        Shape::TwoAxis { has_next: true },
        Shape::TwoAxis { has_next: false },
    ] {
        let of_program = questions_for(&program, shape);
        let of_person = questions_for(&person, shape);
        assert_eq!(
            of_program.keys().collect::<Vec<_>>(),
            of_person.keys().collect::<Vec<_>>()
        );
        let wording = format!("{of_program:?}");
        assert!(!wording.contains("operator_request"), "{shape:?}");
        assert!(!wording.contains("operator_next_message"), "{shape:?}");
        assert_eq!(
            format!("{of_person:?}"),
            format!("{:?}", questions::questions(shape))
        );
    }
}
