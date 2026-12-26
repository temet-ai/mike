use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::call::UsageInfo;
use super::kept::{keep_decision, kept_decision};
use super::{LlmCallOutcome, LlmCallRecord, LlmError, OpenRouterClient};
use crate::llm::CallUsage;
use crate::llm::decisions::record::{CallResult, DecisionContext, RecordInsert};
use crate::llm::decisions::{
    DecisionOutcome, DecisionRequest, DecisionResponse, WireResponse, decisions_url, parse_response,
};
use crate::llm::model_ref::Provider;
use crate::scoped_work::answers::fingerprint;
use crate::store::persistence::PersistHandle;

const RECORD_TIMEOUT: Duration = Duration::from_secs(2);

struct Sent {
    status: u16,
    body: String,
}

fn failure_outcome(e: &LlmError) -> LlmCallOutcome {
    match e {
        LlmError::Timeout => LlmCallOutcome::Timeout,
        LlmError::Http { .. } => LlmCallOutcome::HttpError,
        LlmError::Schema(_) => LlmCallOutcome::SchemaError,
        LlmError::SessionCapReached { .. } => LlmCallOutcome::RefusedSessionCap,
        LlmError::CeilingExceeded { .. } | LlmError::FallbackAllowanceUsed { .. } => {
            LlmCallOutcome::RefusedCeiling
        }
        LlmError::RateLimited { .. } => LlmCallOutcome::RefusedRate,
        LlmError::SpendCeilingExceeded { .. } => LlmCallOutcome::RefusedSpend,
        LlmError::ProviderUnavailable { .. }
        | LlmError::OutOfCredit { .. }
        | LlmError::UsageLimited { ran: false, .. } => LlmCallOutcome::RefusedAdmission,
        _ => LlmCallOutcome::TransportError,
    }
}

fn usage_of(wire: &WireResponse) -> UsageInfo {
    let as_i32 = |n: Option<i64>| n.and_then(|v| i32::try_from(v).ok());
    UsageInfo {
        prompt_tokens: as_i32(wire.usage.input_tokens),
        completion_tokens: as_i32(wire.usage.output_tokens),
        reasoning_tokens: None,
        cached_tokens: None,
        cost_usd: wire.usage.cost,
    }
}

fn body_as_json(body: &str) -> Value {
    serde_json::from_str(body).unwrap_or_else(|_| Value::String(body.to_owned()))
}

fn elapsed_ms(started: Instant) -> Option<i32> {
    i32::try_from(started.elapsed().as_millis()).ok()
}

fn failed(outcome: &'static str, e: &LlmError, started: Instant) -> CallResult {
    CallResult {
        outcome,
        error: Some(e.to_string()),
        latency_ms: elapsed_ms(started),
        ..CallResult::default()
    }
}

fn answered(wire: &WireResponse, raw: String, started: Instant) -> CallResult {
    CallResult {
        outcome: "ok",
        response_raw: Some(raw),
        answers: serde_json::to_value(&wire.answers).ok(),
        question_refusals: i32::try_from(wire.answers.values().filter(|a| a.is_refusal()).count())
            .unwrap_or(i32::MAX),
        served_model: Some(wire.model.clone()),
        provider: wire.provider.clone(),
        generation_id: wire.id.clone(),
        usage: serde_json::to_value(&wire.usage).ok(),
        cost_usd: wire.usage.cost,
        latency_ms: elapsed_ms(started),
        http_status: Some(200),
        error: None,
    }
}

impl OpenRouterClient {
    pub fn with_decision_store(&self, store: PersistHandle) -> Self {
        let mut inner = (*self.inner).clone();
        inner.decision_store = Some(store);
        Self {
            inner: std::sync::Arc::new(inner),
        }
    }

    pub async fn decide(&self, req: &DecisionRequest, ctx: &DecisionContext) -> DecisionOutcome {
        self.recorded(req, ctx, self.decide_unrecorded(req)).await
    }

    pub async fn recorded(
        &self,
        req: &DecisionRequest,
        ctx: &DecisionContext,
        answer: impl Future<Output = (Value, CallResult, Result<DecisionResponse, LlmError>)>,
    ) -> DecisionOutcome {
        let request = serde_json::to_value(req).unwrap_or(Value::Null);
        let asked = fingerprint(self.inner.role, &req.model, &request);
        if let Some(answered) = kept_decision(&asked) {
            return answered;
        }
        let (_, call, result) = answer.await;
        let record_id = self.store_decision(req, &request, ctx, &call).await;
        let outcome = DecisionOutcome { record_id, result };
        keep_decision(&asked, &outcome);
        outcome
    }

    pub async fn decide_unrecorded(
        &self,
        req: &DecisionRequest,
    ) -> (Value, CallResult, Result<DecisionResponse, LlmError>) {
        let request = serde_json::to_value(req).unwrap_or(Value::Null);
        let started = Instant::now();
        let (call, result) = self.call_decision(req, &request, started).await;
        (request, call, result)
    }

    async fn call_decision(
        &self,
        req: &DecisionRequest,
        request: &Value,
        started: Instant,
    ) -> (CallResult, Result<DecisionResponse, LlmError>) {
        if let Err(e) = self.require_api_key() {
            return (failed("no_key", &e, started), Err(e));
        }
        if let Err(e) = self.admit_session() {
            self.record_spend(
                Spend::failed(LlmCallOutcome::RefusedSessionCap, None, None),
                request,
                started,
            );
            return (failed("refused_session_cap", &e, started), Err(e));
        }
        if let Err(e) = self.admit_credit(Provider::OpenRouter) {
            return (failed("refused_spend", &e, started), Err(e));
        }
        let (mut client, mut sent) = self.post_decision(request).await;
        if let Err(error @ LlmError::Transport(_)) = &sent {
            client.record_spend(
                Spend::failed(failure_outcome(error), None, None),
                request,
                started,
            );
            (client, sent) = self.post_decision(request).await;
        }
        let sent = match sent {
            Ok(sent) => sent,
            Err(e) => {
                let outcome = failure_outcome(&e);
                client.record_spend(Spend::failed(outcome, None, None), request, started);
                return (failed(outcome.as_str(), &e, started), Err(e));
            }
        };
        client.read_reply(req, request, sent, started)
    }

    fn read_reply(
        &self,
        req: &DecisionRequest,
        request: &Value,
        sent: Sent,
        started: Instant,
    ) -> (CallResult, Result<DecisionResponse, LlmError>) {
        let status = Some(i32::from(sent.status));
        let reached = if (200..300).contains(&sent.status) {
            Ok(())
        } else {
            Err(LlmError::Http {
                status: sent.status,
            })
        };
        super::note_credit_outcome(Provider::OpenRouter, &self.credit_scope(), &reached);
        if let Err(e) = reached {
            let body = body_as_json(&sent.body);
            self.record_spend(
                Spend::failed(failure_outcome(&e), Some(sent.status), Some(body)),
                request,
                started,
            );
            let call = CallResult {
                response_raw: Some(sent.body),
                http_status: status,
                ..failed("http_error", &e, started)
            };
            return (call, Err(e));
        }
        let wire = match parse_response(&sent.body, req) {
            Ok(wire) => wire,
            Err(e) => {
                let body = body_as_json(&sent.body);
                self.record_spend(
                    Spend::failed(LlmCallOutcome::SchemaError, Some(200), Some(body)),
                    request,
                    started,
                );
                let call = CallResult {
                    response_raw: Some(sent.body),
                    http_status: status,
                    ..failed("schema_error", &e, started)
                };
                return (call, Err(e));
            }
        };
        let usage = usage_of(&wire);
        let stored = json!({ "id": wire.id, "model": wire.model, "answers": wire.answers });
        self.record_spend(
            Spend {
                outcome: LlmCallOutcome::Ok,
                http_status: Some(200),
                usage: Some((&usage, wire.id.as_deref())),
                response_body: Some(stored),
            },
            request,
            started,
        );
        let call = answered(&wire, sent.body, started);
        let response = DecisionResponse {
            usage: CallUsage {
                generation_id: wire.id.clone(),
                cost_usd: usage.cost_usd,
                prompt_tokens: usage.prompt_tokens,
                completion_tokens: usage.completion_tokens,
                latency_ms: elapsed_ms(started),
            },
            model: wire.model,
            answers: wire.answers,
        };
        (call, Ok(response))
    }

    async fn store_decision(
        &self,
        req: &DecisionRequest,
        request: &Value,
        ctx: &DecisionContext,
        call: &CallResult,
    ) -> Option<i64> {
        let store = self.inner.decision_store.as_ref()?;
        let questions = serde_json::to_value(&req.questions).unwrap_or(Value::Null);
        let row = RecordInsert {
            context: ctx,
            model_requested: &req.model,
            state: &req.state,
            questions: &questions,
            request_body: request,
            result: call,
            created_at: None,
        };
        let stored = tokio::time::timeout(
            RECORD_TIMEOUT,
            crate::llm::decisions::store(store).insert_decision_record(row),
        )
        .await;
        stored_id(stored, ctx.point)
    }

    pub fn decisions_endpoint(&self) -> String {
        decisions_url(&self.inner.base_url)
    }

    pub fn with_timeout(&self, timeout: Duration) -> Self {
        let mut inner = (*self.inner).clone();
        inner.timeout = timeout;
        Self {
            inner: std::sync::Arc::new(inner),
        }
    }

    async fn post_decision(&self, body: &Value) -> (Self, Result<Sent, LlmError>) {
        if let Err(error) = self.admit_paid(Provider::OpenRouter) {
            return (self.clone(), Err(error));
        }
        let client = match self.shared_admitted(Provider::OpenRouter).await {
            Ok(client) => client,
            Err(error) => return (self.clone(), Err(error)),
        };
        let sent = client.send_decision(body).await;
        (client, sent)
    }

    async fn send_decision(&self, body: &Value) -> Result<Sent, LlmError> {
        let resp = self
            .inner
            .http
            .post(self.decisions_endpoint())
            .bearer_auth(&self.inner.api_key)
            .header("HTTP-Referer", "https://github.com/temet-ai/mike")
            .header("X-Title", "mike decisions")
            .timeout(self.inner.timeout)
            .json(body)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    LlmError::Timeout
                } else {
                    LlmError::Transport(e.without_url().to_string())
                }
            })?;
        let status = resp.status().as_u16();
        let body = resp
            .text()
            .await
            .map_err(|e| LlmError::Transport(e.without_url().to_string()))?;
        Ok(Sent { status, body })
    }

    fn record_spend(&self, spend: Spend<'_>, request: &Value, started: Instant) {
        let Spend {
            outcome,
            http_status,
            usage,
            response_body,
        } = spend;
        let info = usage.map(|(u, _)| u);
        self.publish_call(
            LlmCallRecord {
                role: self.inner.role,
                model: response_model(response_body.as_ref()).unwrap_or_else(|| self.wire_model()),
                generation_id: usage.and_then(|(_, id)| id).map(str::to_owned),
                prompt_tokens: info.and_then(|u| u.prompt_tokens),
                completion_tokens: info.and_then(|u| u.completion_tokens),
                reasoning_tokens: None,
                cached_tokens: None,
                cost_usd: info.and_then(|u| u.cost_usd),
                latency_ms: elapsed_ms(started),
                outcome,
                http_status: http_status.map(i32::from),
                session_id: self.inner.call_context.session_id,
                steerer_id: self.inner.call_context.steerer_id,
                operator_turn_id: self.inner.call_context.operator_turn_id,
                actor: self.inner.call_context.actor,
                request_body: Some(request.clone()),
                response_body,
            },
            true,
        );
    }
}

struct Spend<'a> {
    outcome: LlmCallOutcome,
    http_status: Option<u16>,
    usage: Option<(&'a UsageInfo, Option<&'a str>)>,
    response_body: Option<Value>,
}

impl Spend<'_> {
    fn failed(outcome: LlmCallOutcome, http_status: Option<u16>, body: Option<Value>) -> Self {
        Self {
            outcome,
            http_status,
            usage: None,
            response_body: body,
        }
    }
}

fn stored_id(
    stored: Result<
        Result<i64, crate::store::persistence::PersistError>,
        tokio::time::error::Elapsed,
    >,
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

fn response_model(body: Option<&Value>) -> Option<String> {
    body.and_then(|b| b.get("model"))
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
}
