use serde_json::json;

use super::{label, turn};
use crate::analysis::judge::input_v2::JudgeInput;
use crate::analysis::judge::two_axis::{Delivery, Reaction, TwoAxisVerdict};
use crate::analysis::judge::{EvidenceQuality, JudgeLabel, JudgeVerdict};
use crate::dossier::turn_receipts::{Call, CallResult, Receipts};
use crate::judge_worker::v2_judge::V2Judged;
use crate::llm::CallUsage;

fn ran(command: &str, output: &str) -> Receipts {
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
    Receipts::of(&[call], 1)
}

fn read_as(delivery: Delivery, evidence_quality: EvidenceQuality) -> V2Judged {
    V2Judged {
        verdict: TwoAxisVerdict {
            reaction: Reaction::Accepted,
            delivery,
            confidence: 0.9,
            rationale: "the text says so".to_owned(),
            unmet_ask: String::new(),
            evidence_quality,
            failure_tags: None,
            severity: None,
        },
        usage: CallUsage::default(),
        input: JudgeInput {
            turn_id: 5,
            text: String::new(),
            builder_version: "test",
            as_of: chrono::Utc::now(),
            next_genuine_request_id: None,
        },
        model: None,
        facts: None,
        jev: None,
    }
}

#[test]
fn a_judge_that_only_read_the_text_cannot_ship_or_verify_a_turn() {
    let unknown = ran("./ship.sh", "done");
    let held = turn(
        read_as(Delivery::Shipped, EvidenceQuality::Verified),
        &unknown,
    );
    assert_eq!(held.verdict.delivery, Delivery::Delivered);
    assert_eq!(held.verdict.evidence_quality, EvidenceQuality::Asserted);
    let facts = held.facts.unwrap_or_default();
    assert_eq!(
        facts["shipment"],
        json!({ "happened": null, "likely": null, "claimed": true })
    );
}

#[test]
fn what_the_calls_prove_counts_even_when_the_judge_missed_it() {
    let shipped = ran("git commit -qm x", "[main 1a2b3c4] x");
    let held = |delivery| {
        let judged = turn(read_as(delivery, EvidenceQuality::Absent), &shipped);
        judged.verdict.delivery
    };
    assert_eq!(held(Delivery::Delivered), Delivery::Shipped);
    assert_eq!(held(Delivery::Shipped), Delivery::Shipped);
    assert_eq!(held(Delivery::Partial), Delivery::Partial);
    let checked = turn(
        read_as(Delivery::Delivered, EvidenceQuality::Absent),
        &ran("cargo test", "ok"),
    );
    assert_eq!(checked.verdict.evidence_quality, EvidenceQuality::Verified);
}

#[test]
fn a_label_is_held_to_the_same_proof() {
    let of = |said: JudgeLabel, receipts: &Receipts| {
        let mut verdict = JudgeVerdict {
            label: said,
            confidence: 0.9,
            rationale: String::new(),
            unmet_ask: String::new(),
            evidence_quality: EvidenceQuality::Asserted,
        };
        let claimed = label(&mut verdict, receipts)["shipment"]["claimed"].clone();
        (verdict.label, claimed)
    };
    let unknown = ran("./ship.sh", "done");
    let shipped = ran("git commit -qm x", "[main 1a2b3c4] x");
    assert_eq!(
        of(JudgeLabel::Shipped, &unknown),
        (JudgeLabel::Accepted, json!(true))
    );
    assert_eq!(
        of(JudgeLabel::Accepted, &shipped),
        (JudgeLabel::Shipped, json!(false))
    );
    assert_eq!(
        of(JudgeLabel::Corrected, &shipped),
        (JudgeLabel::Corrected, json!(false))
    );
}
