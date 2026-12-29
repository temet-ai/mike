use std::time::Duration;

use crate::llm::side_call::SideCallChain;
use crate::llm::{LlmCallContext, LlmError};
use crate::scoped_work::WorkClaim;
use crate::session_state::actors;
use crate::settings::local_llm::without_marked_off;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch_repo::LaunchPersist;
use crate::store::persistence::roster_side_call::SideCallRoster;
use crate::store::persistence::roster_work::RosterJob;

use super::{POLICY, Worker, build_client, prompt};

const JOB_TIMEOUT: Duration = Duration::from_secs(120);
const FALLBACK_CALLS_PER_HOUR: u32 = 60;
const CLAUDE_CALLS_PER_HOUR: u32 = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stop {
    Refused { reason: String, wait_secs: i32 },
    Failed(String),
}

impl From<LlmError> for Stop {
    fn from(error: LlmError) -> Self {
        let reason = error.retry_reason();
        match error.refusal() {
            Some(refusal) => Self::Refused {
                reason,
                wait_secs: refusal.wait_secs(),
            },
            None => Self::Failed(reason),
        }
    }
}

fn failed(error: impl std::fmt::Display) -> Stop {
    Stop::Failed(error.to_string())
}

pub(crate) async fn put_back(persist: &PersistHandle, claim: &WorkClaim, stop: &Stop) {
    let (saved, reason) = match stop {
        Stop::Refused { reason, wait_secs } => (
            persist
                .release_session_work(claim, reason, *wait_secs)
                .await,
            reason,
        ),
        Stop::Failed(reason) => (persist.defer_session_work(claim, reason).await, reason),
    };
    crate::logged::ok_or_warn(
        saved,
        "save roster retry; expired claim recovery retains unsaved work",
    );
    tracing::info!(
        work_id = claim.id,
        session_id = claim.session_id(),
        reason,
        counted = matches!(stop, Stop::Failed(_)),
        "roster work put back for this session"
    );
}

impl Worker {
    pub(super) async fn run_job(&self, job: RosterJob) -> Result<bool, Stop> {
        let result = match tokio::time::timeout(JOB_TIMEOUT, self.refresh(&job)).await {
            Ok(result) => result,
            Err(_) => Err(failed("execution_timeout_uncertain")),
        };
        if let Err(stop) = &result {
            put_back(&self.persist, &job.claim, stop).await;
        }
        result
    }

    pub(super) async fn chain(&self) -> SideCallChain {
        let settings = self.state.in_force.settings();
        let models = without_marked_off(&settings.side_call_models, &settings.side_call_models_off);
        let capabilities = self.persist.capabilities().await;
        SideCallChain::from_models(&models, &capabilities, |model| {
            build_client(&self.state, model)
        })
        .with_max_fallback_calls_per_hour(FALLBACK_CALLS_PER_HOUR)
        .with_max_claude_calls_per_hour(CLAUDE_CALLS_PER_HOUR)
    }

    async fn refresh(&self, job: &RosterJob) -> Result<bool, Stop> {
        if !self.state.in_force.toggles().side_calls {
            return Err(failed("feature_off"));
        }
        let decision =
            actors::calls::decide_current(&self.persist, &POLICY, job.claim.session_id()).await;
        if let Some(skip) = decision.skip() {
            return Err(failed(skip.as_str()));
        }
        if job.turns.is_empty() {
            self.persist
                .settle_session_work(&job.claim, "input_no_longer_available")
                .await
                .map_err(failed)?;
            return Ok(false);
        }
        let chain = self
            .chain()
            .await
            .with_call_context(LlmCallContext::for_session(
                Some(job.claim.session_id()),
                POLICY.actor,
            ));
        let digest = prompt::digest(&job.candidate, &job.turns);
        let outcome = chain
            .verdict::<prompt::RosterAnswer>(prompt::SYSTEM_PROMPT, &digest, prompt::schema())
            .await?;
        let fields = prompt::clean(outcome.value).ok_or_else(|| failed("invalid_roster_answer"))?;
        let completed = self
            .persist
            .launch()
            .complete_roster_work(
                &job.claim,
                SideCallRoster {
                    session_id: job.claim.session_id(),
                    read_through: job.claim.input_changed_at,
                    goal: &fields.goal,
                    next_steps: &fields.next_steps,
                    display_name: &fields.name,
                },
            )
            .await
            .map_err(failed)?;
        tracing::info!(session_id = %job.candidate.session_uuid, work_id = job.claim.id,
            generation = job.claim.generation, fence = job.claim.fence,
            model = %outcome.model, committed = completed.committed,
            updated = completed.updated, "session roster work finished");
        Ok(completed.updated)
    }
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
