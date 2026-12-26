use serde_json::{Value, json};

use super::v2_judge::{V2JudgeConfig, V2Judged, judge_turn_v2};
use crate::analysis::judge::evidence;
use crate::analysis::judge::input_v2::JudgeTurnContext;
use crate::analysis::judge::two_axis::Delivery;
use crate::analysis::judge::{EvidenceQuality, JudgeLabel, JudgeOutcome, JudgeVerdict};
use crate::dossier::turn_receipts::Receipts;
use crate::llm::OpenRouterClient;
use crate::store::persistence::PersistHandle;

fn facts(delivery: &str, claims_a_shipment: bool, receipts: &Receipts) -> Value {
    json!({
        "delivery": delivery,
        "shipment": {
            "happened": receipts.shipped.known(),
            "likely": null,
            "claimed": claims_a_shipment,
        },
        "check": { "happened": receipts.checked.known(), "likely": null, "claimed": null },
    })
}

fn proven_evidence(said: EvidenceQuality, receipts: &Receipts) -> EvidenceQuality {
    match said {
        _ if receipts.passed_on_the_final_state() => EvidenceQuality::Verified,
        EvidenceQuality::Verified => EvidenceQuality::Asserted,
        other => other,
    }
}

fn is_shipped(receipts: &Receipts) -> bool {
    receipts.shipped.known() == Some(true)
}

pub fn turn(mut judged: V2Judged, receipts: &Receipts) -> V2Judged {
    let verdict = &mut judged.verdict;
    let claims_a_shipment = verdict.delivery == Delivery::Shipped;
    verdict.delivery = match verdict.delivery {
        Delivery::Shipped | Delivery::Delivered if is_shipped(receipts) => Delivery::Shipped,
        Delivery::Shipped => Delivery::Delivered,
        other => other,
    };
    verdict.evidence_quality = proven_evidence(verdict.evidence_quality, receipts);
    judged.facts = Some(facts(verdict.delivery.code(), claims_a_shipment, receipts));
    judged
}

pub fn label(verdict: &mut JudgeVerdict, receipts: &Receipts) -> Value {
    let claims_a_shipment = verdict.label == JudgeLabel::Shipped;
    if matches!(verdict.label, JudgeLabel::Shipped | JudgeLabel::Accepted) {
        verdict.label = if is_shipped(receipts) {
            JudgeLabel::Shipped
        } else {
            JudgeLabel::Accepted
        };
    }
    verdict.evidence_quality = proven_evidence(verdict.evidence_quality, receipts);
    facts(verdict.label.outcome_code(), claims_a_shipment, receipts)
}

pub async fn judge_by_reading(
    persist: &PersistHandle,
    llm: &OpenRouterClient,
    cfg: &V2JudgeConfig,
    ctx: &JudgeTurnContext,
) -> Result<V2Judged, JudgeOutcome> {
    let judged = judge_turn_v2(llm, cfg, ctx).await?;
    let receipts = evidence::receipts_of(persist, ctx.turn_id, ctx.tool_call_count).await;
    Ok(turn(judged, &receipts))
}

#[cfg(test)]
#[path = "held_to_receipts_tests.rs"]
mod tests;
