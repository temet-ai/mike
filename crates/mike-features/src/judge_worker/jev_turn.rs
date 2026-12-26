use serde_json::json;

use crate::analysis::judge::input_v2::JudgeTurnContext;
use crate::analysis::judge::jev::{
    self, Composed, JevVerdict, LocalCorrection, Shape, TurnFacts, with_correction_from,
};
use crate::analysis::judge::two_axis::TwoAxisVerdict;
use crate::analysis::judge::{JudgeVerdict, run_judge_with_usage};
use crate::llm::decisions::point::Decider;
use crate::llm::{CallUsage, OpenRouterClient};
use crate::local_judge::prompt::Texts;
use crate::local_judge::{LocalJudge, Said};
use crate::store::persistence::JudgeCandidateRow;
use crate::wire::genuine::PromptAuthor;

use super::v2_judge::{V2JudgeConfig, V2Judged, judge_turn_v2};

#[cfg(test)]
#[path = "jev_turn_tests.rs"]
mod jev_turn_tests;

const REJUDGE_SOURCE: &str = "sonnet_rejudge";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Words {
    pub rationale: String,
    pub unmet_ask: String,
}

pub fn two_axis_verdict(composed: &Composed, words: Option<Words>) -> TwoAxisVerdict {
    let words = words.unwrap_or_else(|| Words {
        rationale: composed.summary(),
        unmet_ask: String::new(),
    });
    TwoAxisVerdict {
        reaction: composed.reaction,
        delivery: composed.delivery,
        confidence: composed.confidence as f32,
        rationale: words.rationale,
        unmet_ask: words.unmet_ask,
        evidence_quality: composed.evidence,
        failure_tags: None,
        severity: None,
    }
}

pub fn legacy_verdict(composed: &Composed, words: Option<Words>) -> JudgeVerdict {
    let words = words.unwrap_or_else(|| Words {
        rationale: composed.summary(),
        unmet_ask: String::new(),
    });
    JudgeVerdict {
        label: composed.label.clone(),
        confidence: composed.confidence as f32,
        rationale: words.rationale,
        unmet_ask: words.unmet_ask,
        evidence_quality: composed.evidence,
    }
}

pub fn with_jev_cost(mut usage: CallUsage, jev: &JevVerdict) -> CallUsage {
    usage.cost_usd = match (usage.cost_usd, jev.asked.cost_usd) {
        (Some(text), Some(jev)) => Some(text + jev),
        (text, jev) => text.or(jev),
    };
    usage
}

pub fn facts_of(ctx: &JudgeTurnContext) -> TurnFacts<'_> {
    TurnFacts {
        turn_id: ctx.turn_id,
        session_id: Some(ctx.session_id),
        asker: ctx.asker,
        request: &ctx.user_prompt,
        assistant_text: &ctx.final_assistant_text,
        tool_call_count: ctx.tool_call_count,
        tool_error_count: ctx.tool_error_count,
        next_message: ctx.next_genuine_text.as_deref(),
    }
}

async fn rejudge(
    decider: &Decider,
    llm: &OpenRouterClient,
    cfg: &V2JudgeConfig,
    ctx: &JudgeTurnContext,
    jev: &JevVerdict,
) -> Option<V2Judged> {
    let second = judge_turn_v2(llm, cfg, ctx).await.ok()?;
    if decider.is_claude() {
        return Some(second);
    }
    let (reaction, delivery) = (second.verdict.reaction, second.verdict.delivery);
    let label = if jev.composed.reaction == reaction {
        "right"
    } else {
        "wrong"
    };
    let evidence = json!({
        "operator_turn_id": ctx.turn_id,
        "reaction": reaction.code(),
        "delivery": delivery.code(),
        "model": second.model.as_deref().unwrap_or(&cfg.model),
        "jev_reaction": jev.composed.reaction.code(),
        "jev_delivery": jev.composed.delivery.code(),
    });
    decider
        .outcome(&jev.asked, label, REJUDGE_SOURCE, evidence)
        .await;
    Some(second)
}

async fn said_by_the_local_model(
    local: Option<&LocalJudge>,
    facts: &TurnFacts<'_>,
) -> Option<Said> {
    let local = local?;
    let state = jev::state::state(facts, true);
    let texts = Texts::of_state(&state).filter(|_| jev::askable(facts))?;
    local.corrected(texts).await
}

async fn with_the_local_answer(
    decider: &Decider,
    mut verdict: JevVerdict,
    said: Option<Said>,
) -> JevVerdict {
    let Some(said) = said else {
        return verdict;
    };
    if let Some(record_id) = verdict.asked.record_id {
        said.store(decider.persist(), record_id).await;
    }
    verdict.local = said.probability().map(|corrected| LocalCorrection {
        composed: with_correction_from(&verdict.asked, corrected),
        model: said.model,
    });
    verdict
}

fn naming_the_local_model(verdict: &JevVerdict, words: Option<Words>) -> Option<Words> {
    let Some(local) = &verdict.local else {
        return words;
    };
    let words = words.unwrap_or_else(|| Words {
        rationale: local.composed.summary(),
        unmet_ask: String::new(),
    });
    Some(Words {
        rationale: format!(
            "{} [{} decided whether the turn was corrected]",
            words.rationale, local.model
        ),
        ..words
    })
}

pub async fn judge_v2(
    decider: &Decider,
    local: Option<&LocalJudge>,
    llm: &OpenRouterClient,
    cfg: &V2JudgeConfig,
    ctx: &JudgeTurnContext,
    threshold: f32,
) -> Option<V2Judged> {
    let shape = Shape::TwoAxis {
        has_next: ctx.next_genuine_text.is_some(),
    };
    let facts = facts_of(ctx);
    let (verdict, said) = tokio::join!(
        Box::pin(jev::decide(decider, &facts, shape, threshold)),
        Box::pin(said_by_the_local_model(
            local.filter(|_| decider.applies()),
            &facts
        )),
    );
    let verdict = Box::pin(with_the_local_answer(decider, verdict?, said)).await;
    let text = if verdict.composed.uncertain() {
        rejudge(decider, llm, cfg, ctx, &verdict).await
    } else {
        None
    };
    let (words, usage) = match text {
        Some(judged) => (
            Some(Words {
                rationale: judged.verdict.rationale,
                unmet_ask: judged.verdict.unmet_ask,
            }),
            judged.usage,
        ),
        None => (None, CallUsage::default()),
    };
    let input = crate::analysis::judge::input_v2::build_judge_input_v2(ctx, cfg.builder);
    Some(V2Judged {
        verdict: two_axis_verdict(verdict.live(), naming_the_local_model(&verdict, words)),
        usage: with_jev_cost(usage, &verdict),
        input,
        model: Some(decider.model().to_owned()),
        jev: Some(verdict),
    })
}

pub struct LegacyJudged {
    pub verdict: JudgeVerdict,
    pub usage: CallUsage,
    pub jev: JevVerdict,
}

pub async fn judge_legacy(
    decider: &Decider,
    llm: &OpenRouterClient,
    c: &JudgeCandidateRow,
    system_prompt: &str,
    user_msg: &str,
    threshold: f32,
) -> Option<LegacyJudged> {
    let facts = TurnFacts {
        turn_id: c.turn_id,
        session_id: None,
        asker: PromptAuthor::Person,
        request: &c.user_prompt,
        assistant_text: &c.final_assistant_text,
        tool_call_count: c.tool_call_count,
        tool_error_count: c.tool_error_count,
        next_message: None,
    };
    let verdict = jev::decide(decider, &facts, Shape::Legacy, threshold).await?;
    let text = if verdict.composed.uncertain() {
        run_judge_with_usage(llm, system_prompt, user_msg, c.turn_id)
            .await
            .ok()
    } else {
        None
    };
    let (words, usage) = match text {
        Some((judged, usage)) => (
            Some(Words {
                rationale: judged.rationale,
                unmet_ask: judged.unmet_ask,
            }),
            usage,
        ),
        None => (None, CallUsage::default()),
    };
    Some(LegacyJudged {
        verdict: legacy_verdict(&verdict.composed, words),
        usage: with_jev_cost(usage, &verdict),
        jev: verdict,
    })
}
