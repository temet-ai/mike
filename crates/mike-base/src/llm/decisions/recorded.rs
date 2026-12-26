use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::fitted::Fitted;
use super::ours::Answered;
use super::record::{CallResult, DecisionContext, RecordInsert};
use super::trace::Draft;
use super::{DecisionOutcome, DecisionRequest, DecisionResponse};
use crate::llm::LlmRole;
use crate::scoped_work::answers::fingerprint;
use crate::scoped_work::execution::{keep_answer, kept_answer};
use crate::store::persistence::{PersistError, PersistHandle};

const RECORD_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Serialize, Deserialize)]
struct Kept {
    record_id: Option<i64>,
    response: DecisionResponse,
}

pub async fn recorded(
    persist: &PersistHandle,
    asked: &DecisionRequest,
    context: &DecisionContext,
    answer: impl Future<Output = Answered>,
    (draft, fitted): (&mut Draft, &Fitted),
) -> DecisionOutcome {
    let request = serde_json::to_value(asked).unwrap_or(Value::Null);
    let answerer = draft.answerer().unwrap_or(&asked.model);
    let print = fingerprint(LlmRole::Decision, answerer, &request);
    let sensitive_to_vectors =
        super::learning::dialogue::active(context.point, context.question_set, &asked.questions);
    if !sensitive_to_vectors && let Some(answered) = kept(&print) {
        draft.kept(asked.questions.len(), &answered, fitted);
        return answered;
    }
    let (_, call, result) = answer.await;
    draft.heard(asked.questions.len(), &result, fitted);
    let record_id = store(persist, asked, &request, context, &call).await;
    draft.recorded(record_id);
    let outcome = DecisionOutcome { record_id, result };
    if !sensitive_to_vectors {
        keep(&print, &outcome);
    }
    outcome
}

fn kept(print: &str) -> Option<DecisionOutcome> {
    let kept: Kept = serde_json::from_value(kept_answer(print)?).ok()?;
    Some(DecisionOutcome {
        record_id: kept.record_id,
        result: Ok(kept.response),
    })
}

fn keep(print: &str, outcome: &DecisionOutcome) {
    let Ok(response) = &outcome.result else {
        return;
    };
    keep_answer(print, || {
        serde_json::to_value(Kept {
            record_id: outcome.record_id,
            response: response.clone(),
        })
        .ok()
    });
}

async fn store(
    persist: &PersistHandle,
    asked: &DecisionRequest,
    request: &Value,
    context: &DecisionContext,
    call: &CallResult,
) -> Option<i64> {
    let questions = serde_json::to_value(&asked.questions).unwrap_or(Value::Null);
    let row = RecordInsert {
        context,
        model_requested: &asked.model,
        state: &asked.state,
        questions: &questions,
        request_body: request,
        result: call,
        created_at: None,
    };
    let stored = tokio::time::timeout(
        RECORD_TIMEOUT,
        super::store(persist).insert_decision_record(row),
    )
    .await;
    stored_id(stored, context.point)
}

fn stored_id(
    stored: Result<Result<i64, PersistError>, tokio::time::error::Elapsed>,
    point: &str,
) -> Option<i64> {
    let error = match stored {
        Ok(Ok(id)) => return Some(id),
        Ok(Err(error)) => error.to_string(),
        Err(_) => "the insert timed out".to_owned(),
    };
    tracing::warn!(%error, point, "decisions: failed to record a decision");
    None
}
