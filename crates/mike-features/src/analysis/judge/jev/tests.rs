use std::collections::BTreeMap;

use super::compose::{Composed, FAULT_AT, Seen, label_of};
use super::questions::{self, Open, Shape};
use crate::analysis::judge::evidence::NOT_READ;
use crate::analysis::judge::two_axis::{Delivery, Reaction};
use crate::analysis::judge::{EvidenceQuality, JudgeLabel};
use crate::dossier::turn_receipts::{Receipts, Settled};
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::{Answer, Question};
use crate::store::persistence::operator_turns::projection::map_legacy_outcome;

pub(super) fn noul(noul: f64) -> Answer {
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

pub(super) type Said<'a> = (&'a str, f64);

fn asked_in(shape: Shape) -> BTreeMap<String, Question> {
    match shape {
        Shape::Legacy => questions::legacy_questions(),
        Shape::TwoAxis { has_next } => {
            let mut asked = questions::stop_questions(Open::NEITHER);
            asked.extend(
                has_next
                    .then(questions::reply_questions)
                    .unwrap_or_default(),
            );
            asked
        }
    }
}

pub(super) fn answered(
    shape: Shape,
    reaction: Said<'_>,
    delivery: Said<'_>,
    yes: &[Said<'_>],
) -> Asked {
    let mut answers: BTreeMap<String, Answer> = asked_in(shape)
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

fn compose(asked: &Asked, shape: Shape) -> Option<Composed> {
    let nothing_seen = Seen {
        receipts: &NOT_READ.receipts,
        is_answered: true,
    };
    super::compose::compose(asked, shape, &nothing_seen)
}

fn when_shipped(
    shape: Shape,
    reaction: Said<'_>,
    delivery: Said<'_>,
    yes: &[Said<'_>],
) -> anyhow::Result<Composed> {
    let receipts = Receipts {
        shipped: Settled::Happened,
        ..NOT_READ.receipts.clone()
    };
    let seen = Seen {
        receipts: &receipts,
        is_answered: true,
    };
    super::compose::compose(&answered(shape, reaction, delivery, yes), shape, &seen)
        .ok_or_else(|| anyhow::anyhow!("no composition"))
}

pub(super) const NEXT: Shape = Shape::TwoAxis { has_next: true };
pub(super) const NO_NEXT: Shape = Shape::TwoAxis { has_next: false };
pub(super) const ACCEPTED: Said<'_> = ("accepted", 0.8);
pub(super) const DONE: Said<'_> = ("delivered", 0.9);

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
fn compose_legacy_proven_shipment_is_shipped_and_only_asserts_its_check() -> anyhow::Result<()> {
    let c = when_shipped(Shape::Legacy, ACCEPTED, DONE, &[(questions::CHECKED, 0.9)])?;
    assert_eq!(c.label, JudgeLabel::Shipped);
    assert_eq!(c.evidence, EvidenceQuality::Asserted);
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
    let claimed = composed(NO_NEXT, ACCEPTED, DONE, &[(questions::SHIPPED, 0.8)])?;
    assert_eq!(claimed.label, JudgeLabel::Unknown);
    let shipped = when_shipped(NO_NEXT, ACCEPTED, DONE, &[])?;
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
    let shipped = when_shipped(NEXT, leaves, DONE, &[])?;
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
    let c = when_shipped(NO_NEXT, ACCEPTED, ("partial", 0.8), &[])?;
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
fn every_option_the_model_can_choose_is_a_reaction_or_a_delivery_the_verdict_knows()
-> anyhow::Result<()> {
    let asked = asked_in(NEXT);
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
fn compose_answers_to_the_earlier_questions_give_no_verdict() {
    let earlier = BTreeMap::from([
        ("delivered_the_ask".to_owned(), noul(0.9)),
        ("operator_accepted".to_owned(), noul(0.9)),
    ]);
    assert!(compose(&Asked::answered(earlier), NEXT).is_none());
}
