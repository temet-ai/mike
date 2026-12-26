use serde_json::json;

use super::compose::{Composed, Seen, axes_answered, compose};
use super::questions::{self, Open};
use super::state_tests::facts;
use super::tests::{ACCEPTED, DONE, NEXT, NO_NEXT, Said, answered};
use super::{open, stop_questions};
use crate::analysis::judge::EvidenceQuality;
use crate::analysis::judge::evidence::{NOT_READ, TurnEvidence};
use crate::analysis::judge::two_axis::{Delivery, Reaction};
use crate::dossier::turn_receipts::{Call, CallResult, Receipts};
use crate::llm::decisions::point::Asked;

fn ran(command: &str, output: &str) -> TurnEvidence {
    let call = Call {
        use_id: 1,
        tool_name: "Bash".to_owned(),
        command: Some(command.to_owned()),
        result: Some(CallResult {
            text: output.to_owned(),
            is_error: false,
        }),
        ..Call::default()
    };
    TurnEvidence {
        receipts: Receipts::of(&[call], 1),
        ..TurnEvidence::default()
    }
}

fn composed_with(evidence: &TurnEvidence, yes: &[Said<'_>]) -> Option<Composed> {
    let seen = Seen {
        receipts: &evidence.receipts,
        is_answered: true,
    };
    compose(&answered(NO_NEXT, ACCEPTED, DONE, yes), NO_NEXT, &seen)
}

#[test]
fn a_claimed_shipment_no_tool_could_have_made_is_a_delivery_with_an_unproven_claim() {
    let nothing_ran = TurnEvidence {
        receipts: Receipts::of(&[], 0),
        ..TurnEvidence::default()
    };
    let c = composed_with(&nothing_ran, &[(questions::SHIPPED, 0.95)]);
    assert_eq!(c.as_ref().map(|c| c.delivery), Some(Delivery::Delivered));
    assert_eq!(
        c.map(|c| c.axes.shipment.is_claimed_without_proof()),
        Some(true)
    );
}

#[test]
fn a_shipment_the_tools_prove_counts_without_a_claim() {
    let shipped = ran("git commit -qm x", "[main 1a2b3c4] x");
    let c = composed_with(&shipped, &[(questions::SHIPPED, 0.1)]);
    assert_eq!(c.map(|c| c.delivery), Some(Delivery::Shipped));
}

#[test]
fn only_a_check_that_passed_on_the_final_state_verifies_a_turn() {
    let sure = [
        (questions::CHECKED, 0.95),
        (questions::CHECK_HAPPENED, 0.95),
    ];
    let evidence_of = |evidence: &TurnEvidence| composed_with(evidence, &sure).map(|c| c.evidence);
    assert_eq!(
        evidence_of(&ran("cargo test", "ok")),
        Some(EvidenceQuality::Verified)
    );
    for (why, command, output) in [
        ("nothing was checked", "ls", "a.rs"),
        ("mike does not know the command", "./verify.sh", "fine"),
        (
            "the pipe hides the result",
            "cargo test 2>&1 | tail -3",
            "ok",
        ),
        (
            "code changed after it",
            "cargo test && sed -i s/a/b/ x.rs",
            "ok",
        ),
    ] {
        let found = evidence_of(&ran(command, output));
        assert_eq!(found, Some(EvidenceQuality::Asserted), "{why}");
    }
}

#[test]
fn a_turn_without_a_final_answer_is_judged_on_its_reply_alone() {
    let shipped = ran("git commit -qm x", "[main 1a2b3c4] x");
    let about_the_reply = [questions::REACTION, questions::FINDS_FAULT];
    let mut answers = answered(NEXT, ACCEPTED, DONE, &[(questions::FINDS_FAULT, 0.9)]).answers;
    answers.retain(|key, _| about_the_reply.contains(&key.as_str()));
    let asked = Asked::answered(answers);
    let seen = Seen {
        receipts: &shipped.receipts,
        is_answered: false,
    };
    let c = compose(&asked, NEXT, &seen);
    assert_eq!(
        c.map(|c| (c.reaction, c.delivery, c.evidence)),
        Some((
            Reaction::Corrected,
            Delivery::NotApplicable,
            EvidenceQuality::Absent
        ))
    );
}

#[test]
fn no_claim_and_no_estimate_makes_a_shipment_the_tools_do_not_prove() {
    let unknown = ran("./ship.sh", "done");
    let of = |claimed: f64, estimated: f64| {
        let said = [
            (questions::SHIPPED, claimed),
            (questions::SHIPMENT_HAPPENED, estimated),
        ];
        composed_with(&unknown, &said).map(|c| (c.delivery, c.facts()["shipment"].clone()))
    };
    let kept = |likely: bool, claimed: bool| {
        let shipment = json!({ "happened": null, "likely": likely, "claimed": claimed });
        Some((Delivery::Delivered, shipment))
    };
    assert_eq!(of(0.9, 0.8), kept(true, true));
    assert_eq!(of(0.99, 0.99), kept(true, true));
    assert_eq!(of(0.9, 0.6), kept(false, true));
    assert_eq!(of(0.2, 0.9), kept(true, false));
}

#[test]
fn a_verdict_keeps_what_was_proven_apart_from_what_was_said() {
    let shipped = ran("git commit -qm x", "[main 1a2b3c4] x");
    let said = [(questions::SHIPPED, 0.1), (questions::CHECKED, 0.9)];
    let facts = composed_with(&shipped, &said).map(|c| c.facts());
    assert_eq!(
        facts,
        Some(json!({
            "delivery": "shipped",
            "shipment": { "happened": true, "likely": null, "claimed": false },
            "check": { "happened": false, "likely": null, "claimed": true },
        }))
    );
}

#[test]
fn facts_the_tools_settle_are_not_asked() {
    let tested = ran("cargo test", "ok");
    let mut turn = facts("done", None);
    turn.evidence = &tested;
    let asked = open(&turn);
    assert_eq!(asked, Open::NEITHER);
    let questions = stop_questions(&turn, asked);
    assert!(questions.contains_key(questions::CHECKED));
    assert!(!questions.contains_key(questions::CHECK_HAPPENED));
    turn.evidence = &NOT_READ;
    assert_eq!(open(&turn), Open::BOTH);
}

#[test]
fn axes_answered_reads_each_half_of_a_split_judgement() {
    let of = |shape, keep: &[&str]| {
        let mut asked = answered(shape, ACCEPTED, DONE, &[]);
        asked.answers.retain(|key, _| keep.contains(&key.as_str()));
        axes_answered(&asked, false)
    };
    assert_eq!(
        of(NEXT, &[questions::REACTION, questions::FINDS_FAULT]),
        (Some(Reaction::Accepted), None)
    );
    assert_eq!(
        of(NO_NEXT, &[questions::DELIVERY, questions::SHIPPED]),
        (None, Some(Delivery::Delivered))
    );
}
