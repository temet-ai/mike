use std::collections::HashMap;

use tracing::warn;

use super::record::EvaluationScope;
use crate::llm::openrouter::thread_call::{Answer, Continued};
use crate::llm::{LlmCallContext, LlmError, OpenRouterClient};
use crate::steerer::fleet::context::{DebounceLedger, EvalTarget};
use crate::steerer::registry::Steerer;
use crate::steerer::verdict::{SteererVerdict, steerer_verdict_schema};

pub fn resolve_effective_client(
    base_llm: &OpenRouterClient,
    steerer: &Steerer,
    scope: Option<&EvaluationScope>,
) -> OpenRouterClient {
    let model_resolved = if steerer.model.is_empty() {
        base_llm.clone()
    } else {
        match base_llm.with_model(steerer.model.clone()) {
            Ok(c) => c,
            Err(e) => {
                warn!(error = %e, model = %steerer.model, "steerer fleet: model override failed — using fleet default");
                base_llm.clone()
            }
        }
    };
    model_resolved.with_call_context(LlmCallContext {
        session_id: scope.map(|s| s.session_db_id),
        steerer_id: Some(steerer.id),
        operator_turn_id: scope.map(|s| s.operator_turn_id),
        actor: Some("fleet_steerer"),
    })
}

pub enum VerdictAttempt {
    Success(Box<Answer<SteererVerdict>>),
    Refused,
    Failed,
}

fn log_verdict_call_refused(target: &EvalTarget, steerer_id: i64, e: &LlmError) {
    warn!(
        request_id = target.raw_id,
        session_id = %target.session_id,
        steerer_id,
        error = %e,
        "steerer fleet: evaluation window stopped — call governor refused (ceiling/rate limit)"
    );
}

fn log_verdict_call_failed(target: &EvalTarget, steerer_id: i64, e: &LlmError) {
    warn!(
        request_id = target.raw_id,
        session_id = %target.session_id,
        steerer_id,
        error = %e,
        "steerer fleet: LLM verdict error — skipping steerer (fail-closed)"
    );
}

fn allow_debounce_retry(
    debounce: &mut HashMap<(String, i64), DebounceLedger>,
    target: &EvalTarget,
    steerer_id: i64,
) {
    if let Some(ledger) = debounce.get_mut(&(target.session_id.clone(), steerer_id)) {
        ledger.allow_retry();
    }
}

pub struct Call<'a> {
    pub llm: &'a OpenRouterClient,
    pub system: &'a str,
    pub full: &'a str,
    pub continued: Option<Continued<'a>>,
    pub saved: bool,
}

impl Call<'_> {
    async fn ask(&self) -> Result<Answer<SteererVerdict>, LlmError> {
        let schema = steerer_verdict_schema();
        if self.saved {
            return self
                .llm
                .verdict_in_thread(self.system, self.full, self.continued, &schema)
                .await;
        }
        let (value, usage) = self
            .llm
            .verdict_with_usage(self.system, self.full, schema)
            .await?;
        Ok(Answer {
            value,
            usage,
            conversation: None,
        })
    }
}

pub async fn attempt_verdict(
    call: &Call<'_>,
    target: &EvalTarget,
    steerer: &Steerer,
    debounce: &mut HashMap<(String, i64), DebounceLedger>,
) -> VerdictAttempt {
    match call.ask().await {
        Ok(answer) => VerdictAttempt::Success(Box::new(answer)),
        Err(e) if e.is_refusal() => {
            log_verdict_call_refused(target, steerer.id, &e);
            allow_debounce_retry(debounce, target, steerer.id);
            VerdictAttempt::Refused
        }
        Err(e) => {
            log_verdict_call_failed(target, steerer.id, &e);
            allow_debounce_retry(debounce, target, steerer.id);
            VerdictAttempt::Failed
        }
    }
}
