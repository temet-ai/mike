use async_trait::async_trait;
use serde_json::Value;

use super::{AnswerEngine, AnswerRequest, EngineError};
use crate::base_state::BaseState;
use crate::wright::investigate::{
    self, EngineerContext, RunEnd, RunMode, RunRequest, StartRefused,
};

pub(crate) struct EngineerAnswers {
    state: BaseState,
}

impl EngineerAnswers {
    pub(crate) fn for_state(state: &BaseState) -> Self {
        Self {
            state: state.clone(),
        }
    }
}

fn refused(refusal: StartRefused) -> EngineError {
    match refusal {
        StartRefused::Busy
        | StartRefused::Overloaded(_)
        | StartRefused::DailyLimit { .. }
        | StartRefused::Limited { .. } => EngineError::Busy(refusal.to_string()),
        StartRefused::Disabled | StartRefused::Unavailable(_) => {
            EngineError::NotAvailable(refusal.to_string())
        }
        StartRefused::Launch { .. } => EngineError::Failed(refusal.to_string()),
    }
}

fn settled(end: RunEnd, output: Result<Value, String>) -> Result<Value, EngineError> {
    match end {
        RunEnd::Killed { reason } => Err(EngineError::Failed(format!(
            "the answer run was stopped: {reason}"
        ))),
        RunEnd::Exited { .. } => output.map_err(EngineError::Failed),
    }
}

#[async_trait]
impl AnswerEngine for EngineerAnswers {
    async fn answer(&self, request: AnswerRequest) -> Result<Value, EngineError> {
        let ctx = EngineerContext::from_state(&self.state)
            .await
            .map_err(EngineError::NotAvailable)?;
        let run = RunRequest::new(RunMode::Answer, request.brief, request.inputs);
        let handle = investigate::start_run(&ctx, run).await.map_err(refused)?;
        let outcome = investigate::wait(handle).await;
        settled(outcome.end, outcome.output)
    }

    async fn available(&self) -> Result<(), String> {
        EngineerContext::from_state(&self.state).await.map(|_| ())
    }

    async fn stopped(&self) {
        let Ok(ctx) = EngineerContext::from_state(&self.state).await else {
            return;
        };
        if let Err(e) = investigate::reconcile::reconcile(&ctx.persist, &ctx.machine).await {
            tracing::warn!(error = %e, "wright: the run of a lost reply could not be ended; the next start ends it");
        }
    }
}
