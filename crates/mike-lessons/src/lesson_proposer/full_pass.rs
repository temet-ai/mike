use serde::Serialize;
use serde_json::Value;

use super::skill_author::AuthorPassReport;
use super::skill_eval::EvalPassReport;
use super::techniques::{self, TechniqueReport};
use super::topics::TopicPassReport;
use super::{ProposerDeps, ProposerReport, run_aggregate, skill_author, skill_eval, topics};

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct FullPass {
    pub proposer: ProposerReport,
    pub techniques: TechniqueReport,
    pub topics: TopicPassReport,
    pub skill_author: AuthorPassReport,
    pub skill_eval: EvalPassReport,
}

impl FullPass {
    pub fn counts(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

pub async fn run_full_pass(deps: &ProposerDeps<'_>) -> FullPass {
    let one = manual_correction(deps).await;
    let mut pass = periodic(deps).await;
    match one {
        Ok(r) => {
            pass.proposer.candidates += r.candidates;
            pass.proposer.evidence_only += r.evidence_only;
            pass.proposer.awaiting_embedding += r.awaiting_embedding;
            pass.proposer.awaiting_project += r.awaiting_project;
            pass.proposer.awaiting_repeat += r.awaiting_repeat;
            pass.proposer.awaiting_answer += r.awaiting_answer;
            pass.proposer.errors += r.errors;
            pass.proposer.budget_exhausted |= r.budget_exhausted;
        }
        Err(error) => {
            tracing::warn!(%error,"manual correction failed");
            pass.proposer.errors += 1;
        }
    }
    pass
}

async fn manual_correction(
    deps: &ProposerDeps<'_>,
) -> Result<ProposerReport, crate::store::persistence::PersistError> {
    use crate::store::persistence::{eval_repo::EvalPersist as _, scoped_work::inputs::Completion};
    let db = deps.persist;
    let mut report = ProposerReport::default();
    let Some(allowance) = super::quiet_budget::allowance(db).await else {
        return Ok(report);
    };
    let Some(job) = db.eval().claim_correction(allowance).await? else {
        return Ok(report);
    };
    let result = crate::scoped_work::execution::scoped(db, &job, async {
        report = super::corrections(deps).await;
        if report.budget_exhausted {
            return Completion::Wait("budget", 300);
        }
        if report.errors > 0 {
            return Completion::Failure("proposal_failed");
        }
        Completion::Empty
    })
    .await;
    if !matches!(result, Completion::Accepted(..)) {
        job.finish(db, result).await?;
    }
    Ok(report)
}

pub(crate) async fn periodic(deps: &ProposerDeps<'_>) -> FullPass {
    let prompts = &deps.settings.prompts;
    let proposer = run_aggregate(deps, false).await;
    let techniques = techniques::run_pass(deps).await;
    let (persist, llm, decisions) = (deps.persist, deps.llm, deps.decisions);
    let topics = topics::run_pass(persist, llm, decisions, &prompts.topic, topics::BATCH).await;
    let skill_author = skill_author::run_pass(persist, llm, &prompts.skill_author).await;
    let calls = skill_eval::EvalCalls { prompts, decisions };
    let skill_eval = skill_eval::run_pass_with(persist, llm, calls).await;
    FullPass {
        proposer,
        techniques,
        topics,
        skill_author,
        skill_eval,
    }
}
