use std::time::Duration;

use crate::llm::LlmCallContext;
use crate::llm::side_call::SideCallChain;
use crate::scoped_work::WorkClaim;
use crate::session_state::actors;
use crate::store::persistence::launch_repo::LaunchPersist;
use crate::store::persistence::roster_side_call::SideCallRoster;
use crate::store::persistence::roster_work::RosterJob;

use super::{POLICY, Worker, build_client, prompt};

const JOB_TIMEOUT: Duration = Duration::from_secs(120);
const FALLBACK_CALLS_PER_HOUR: u32 = 12;

impl Worker {
    pub(super) async fn run_job(&self, job: RosterJob) -> Result<bool, String> {
        let result = match tokio::time::timeout(JOB_TIMEOUT, self.refresh(&job)).await {
            Ok(result) => result,
            Err(_) => Err("execution_timeout_uncertain".to_owned()),
        };
        if let Err(reason) = &result {
            self.defer(&job.claim, reason).await;
        }
        result
    }

    async fn defer(&self, claim: &WorkClaim, reason: &str) {
        crate::logged::ok_or_warn(
            self.persist.defer_session_work(claim, reason).await,
            "save roster retry; expired claim recovery retains unsaved work",
        );
        tracing::info!(
            work_id = claim.id,
            session_id = claim.session_id(),
            reason,
            "roster work deferred for this session"
        );
    }

    async fn chain_for(&self, session_id: i64) -> SideCallChain {
        let models = self.state.in_force.settings().side_call_models.clone();
        let capabilities = self.persist.capabilities().await;
        SideCallChain::from_models(&models, &capabilities, |model| {
            build_client(&self.state, model)
        })
        .with_max_fallback_calls_per_hour(FALLBACK_CALLS_PER_HOUR)
        .with_call_context(LlmCallContext::for_session(Some(session_id), POLICY.actor))
    }

    async fn refresh(&self, job: &RosterJob) -> Result<bool, String> {
        if !self.state.in_force.toggles().side_calls {
            return Err("feature_off".to_owned());
        }
        let decision =
            actors::calls::decide_current(&self.persist, &POLICY, job.claim.session_id()).await;
        if let Some(skip) = decision.skip() {
            return Err(skip.as_str().to_owned());
        }
        if job.turns.is_empty() {
            self.persist
                .settle_session_work(&job.claim, "input_no_longer_available")
                .await
                .map_err(|error| error.to_string())?;
            return Ok(false);
        }
        let chain = self.chain_for(job.claim.session_id()).await;
        let digest = prompt::digest(&job.candidate, &job.turns);
        let outcome = chain
            .verdict::<prompt::RosterAnswer>(prompt::SYSTEM_PROMPT, &digest, prompt::schema())
            .await
            .map_err(|error| error.to_string())?;
        let fields =
            prompt::clean(outcome.value).ok_or_else(|| "invalid_roster_answer".to_owned())?;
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
            .map_err(|error| error.to_string())?;
        tracing::info!(session_id = %job.candidate.session_uuid, work_id = job.claim.id,
            generation = job.claim.generation, fence = job.claim.fence,
            model = %outcome.model, committed = completed.committed,
            updated = completed.updated, "session roster work finished");
        Ok(completed.updated)
    }
}
