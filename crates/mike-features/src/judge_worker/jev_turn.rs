use serde_json::json;

use crate::analysis::exchange::Closing;
use crate::analysis::judge::evidence::{self, TurnEvidence};
use crate::analysis::judge::input_v2::JudgeTurnContext;
use crate::analysis::judge::jev::{
    self, Composed, JevVerdict, LocalCorrection, Shape, Stop, TurnFacts, Unjudged,
    with_correction_from,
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
pub(super) mod jev_turn_tests;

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
    usage.cost_usd = match (usage.cost_usd, jev.cost_usd()) {
        (Some(text), Some(jev)) => Some(text + jev),
        (text, jev) => text.or(jev),
    };
    usage
}

pub fn facts_of<'a>(ctx: &'a JudgeTurnContext, evidence: &'a TurnEvidence) -> TurnFacts<'a> {
    TurnFacts {
        turn_id: ctx.turn_id,
        session_id: Some(ctx.session_id),
        asker: ctx.asker,
        request: &ctx.user_prompt,
        closing: ctx.closing(),
        tool_call_count: ctx.tool_call_count,
        tool_error_count: ctx.tool_error_count,
        next_message: ctx.next_genuine_text.as_deref(),
        stop: Stop {
            aborted: ctx.stopped.aborted,
            interrupted: ctx.stopped.interrupted,
            closed_at: Some(ctx.closed_at),
            replied_at: ctx.next_genuine_at,
            reply_request_id: ctx.next_genuine_request_id,
        },
        evidence,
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
    let state = jev::state::reply_state(facts, &facts.next_prompt()?);
    let texts = Texts::of_state(&state).filter(|_| jev::askable(facts))?;
    local.corrected(texts).await
}

async fn with_the_local_answer(
    decider: &Decider,
    facts: &TurnFacts<'_>,
    mut verdict: JevVerdict,
    said: Option<Said>,
) -> JevVerdict {
    let Some(said) = said else {
        return verdict;
    };
    if let Some(record_id) = verdict.asked.record_id {
        said.store(decider.persist(), record_id).await;
    }
    verdict.local = said.probability().and_then(|corrected| {
        let composed = with_correction_from(&verdict.asked, corrected, &jev::seen(facts))?;
        Some(LocalCorrection {
            composed,
            corrected,
            model: said.model,
        })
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
    second: Option<&OpenRouterClient>,
    cfg: &V2JudgeConfig,
    ctx: &JudgeTurnContext,
    threshold: f32,
) -> Result<V2Judged, Unjudged> {
    let shape = Shape::TwoAxis {
        has_next: ctx.next_genuine_text.is_some(),
    };
    let evidence = evidence::load_one(decider.persist(), ctx).await;
    let facts = facts_of(ctx, &evidence);
    let (verdict, said) = tokio::join!(
        Box::pin(jev::try_decide(decider, &facts, shape, threshold)),
        Box::pin(said_by_the_local_model(
            local.filter(|_| decider.applies()),
            &facts
        )),
    );
    let verdict = Box::pin(with_the_local_answer(decider, &facts, verdict?, said)).await;
    let text = match second.filter(|_| verdict.composed.uncertain()) {
        Some(llm) => rejudge(decider, llm, cfg, ctx, &verdict).await,
        None => None,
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
    let input = crate::analysis::judge::input_v2::build_judge_input_v2(ctx);
    Ok(V2Judged {
        verdict: two_axis_verdict(verdict.live(), naming_the_local_model(&verdict, words)),
        usage: with_jev_cost(usage, &verdict),
        input,
        model: Some(decider.model().to_owned()),
        facts: Some(verdict.live().facts()),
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
    let evidence = TurnEvidence {
        receipts: evidence::receipts_of(decider.persist(), c.turn_id, c.tool_call_count).await,
        ..TurnEvidence::default()
    };
    let facts = TurnFacts {
        turn_id: c.turn_id,
        session_id: None,
        asker: PromptAuthor::Person,
        request: &c.user_prompt,
        closing: Closing::answered(&c.final_assistant_text),
        tool_call_count: c.tool_call_count,
        tool_error_count: c.tool_error_count,
        next_message: None,
        stop: Stop::default(),
        evidence: &evidence,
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
