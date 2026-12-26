use serde_json::{Value, json};

use super::{SessionDecision, SessionJev};
use crate::judge_worker::session_end::run::SessionJudgementV3;
use crate::llm::decisions::point::Decider;

#[derive(Debug, Clone, PartialEq)]
pub struct ModelView {
    pub outcome: String,
    pub quality: f64,
}

pub fn keeps_model(decision: &SessionDecision) -> bool {
    decision.outcome == "unknown" && decision.quality.is_none() && decision.held_back.is_none()
}

pub fn apply_live(judged: &mut SessionJudgementV3, decision: &SessionDecision) -> ModelView {
    let before = ModelView {
        outcome: judged.verdict.outcome.clone(),
        quality: judged.verdict.quality_score,
    };
    if keeps_model(decision) {
        return before;
    }
    judged.verdict.outcome = decision.outcome.to_owned();
    judged.verdict.quality_score = decision.quality.unwrap_or(0.0);
    judged.quality_unknown = decision.quality.is_none();
    before
}

pub fn composed_live(decision: &SessionDecision, before: &ModelView) -> Value {
    let mut verdict = decision.json();
    if let Some(map) = verdict.as_object_mut() {
        map.insert(
            "model_view".to_owned(),
            json!({ "outcome": before.outcome, "quality": before.quality }),
        );
    }
    verdict
}

pub async fn mark_live(
    decider: &Decider,
    jev: &SessionJev,
    before: &ModelView,
    verdict: Option<i64>,
) {
    super::mark(decider, jev, composed_live(&jev.decision, before), verdict).await;
}
