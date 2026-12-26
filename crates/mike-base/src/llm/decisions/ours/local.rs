use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use reqwest::redirect::Policy;
use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::sync::{Semaphore, SemaphorePermit};

use super::fit;
use super::parts::Parts;
use super::routes::{Corrections, Lane};
use super::sheet::{self, Sheet};
use super::{Answered, outcome_of};
use crate::analysis::embeddings::egress::is_loopback_url;
use crate::llm::decisions::record::CallResult;
use crate::llm::decisions::{Answer, DecisionRequest, DecisionResponse, schema_error};
use crate::llm::{CallUsage, LlmError};
use crate::settings::SettingsOverlay;

pub const PROVIDER: &str = "local";
const NO_SHEETS_HERE: [u16; 2] = [404, 501];

static HTTP: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| {
    crate::http_client::builder("local-decisions")
        .connect_timeout(CONNECT_WITHIN)
        .redirect(Policy::none())
        .no_proxy()
        .build()
        .inspect_err(
            |error| tracing::error!(%error, "decisions: no HTTP client for the local model"),
        )
        .ok()
});

const CONNECT_WITHIN: Duration = Duration::from_millis(800);

static ONE_AT_A_TIME: Semaphore = Semaphore::const_new(1);

#[derive(Debug, Clone, PartialEq)]
pub struct LocalModel {
    url: String,
    pub(super) served_as: String,
    recorded_as: String,
    may_leave: bool,
    pub(super) corrections: Corrections,
}

pub(super) struct Read {
    pub answer: Answer,
    pub raw: Value,
    pub tokens: i32,
}

impl LocalModel {
    pub fn of(overlay: &SettingsOverlay) -> Self {
        Self {
            url: overlay.decisions_local_url.clone(),
            served_as: overlay.decisions_local_model.clone(),
            recorded_as: format!("{PROVIDER}/{}", overlay.decisions_local_model),
            may_leave: overlay.semantic_allow_remote_embedding,
            corrections: Corrections::of_setting(
                &overlay.decisions_local_corrections,
                &overlay.decisions_local_model,
            ),
        }
    }

    pub fn name(&self) -> &str {
        &self.recorded_as
    }

    pub async fn answer(
        &self,
        point: &str,
        request: &DecisionRequest,
        lane: Lane,
        within: Duration,
    ) -> Answered {
        let body = serde_json::to_value(request).unwrap_or(Value::Null);
        let started = Instant::now();
        let parts = Parts::default();
        let turn = self.turn_in(lane, within).await;
        parts.waited(started.elapsed());
        let asked = match turn {
            Ok(_turn) => {
                let answers = self.every_question(point, request, lane, &parts);
                tokio::time::timeout(within, answers).await
            }
            Err(busy) => Ok(Err(busy)),
        };
        let took = started.elapsed();
        let latency_ms = i32::try_from(took.as_millis()).ok();
        let (outcome, result) = match asked {
            Ok(Ok(read)) => {
                return self.answered(body, read, latency_ms, &parts.adding_up_to(took));
            }
            Ok(Err(error)) => (outcome_of(&error), error),
            Err(_) => ("timeout", LlmError::Timeout),
        };
        let call = CallResult {
            outcome,
            error: Some(result.to_string()),
            served_model: Some(self.recorded_as.clone()),
            provider: Some(PROVIDER.to_owned()),
            usage: Some(json!({ "parts_ms": parts.adding_up_to(took) })),
            latency_ms,
            ..CallResult::default()
        };
        (body, call, Err(result))
    }

    async fn turn_in(
        &self,
        lane: Lane,
        within: Duration,
    ) -> Result<Option<SemaphorePermit<'static>>, LlmError> {
        if lane != Lane::Background {
            return Ok(None);
        }
        match tokio::time::timeout(within, ONE_AT_A_TIME.acquire()).await {
            Ok(Ok(turn)) => Ok(Some(turn)),
            _ => Err(LlmError::ProviderUnavailable {
                model: self.recorded_as.clone(),
                provider: PROVIDER,
                missing: "it was busy with other background calls".to_owned(),
            }),
        }
    }

    async fn every_question(
        &self,
        point: &str,
        request: &DecisionRequest,
        lane: Lane,
        parts: &Parts,
    ) -> Result<BTreeMap<String, Read>, LlmError> {
        if !self.may_leave && !is_loopback_url(&self.url) {
            return Err(LlmError::Transport(
                "the local model is on another machine and semantic.allow_remote_embedding is off"
                    .to_owned(),
            ));
        }
        match self.on_one_sheet(point, request, parts).await {
            Err(LlmError::Http { status }) if NO_SHEETS_HERE.contains(&status) => {
                self.one_by_one(point, request, lane, parts).await
            }
            done => done,
        }
    }

    async fn on_one_sheet(
        &self,
        point: &str,
        request: &DecisionRequest,
        parts: &Parts,
    ) -> Result<BTreeMap<String, Read>, LlmError> {
        let limits = fit::sheet_chars(point);
        for (at, chars) in limits.iter().enumerate() {
            let sheet = Sheet::of(request, *chars)?;
            match self.post("/v1/systemone", &sheet, parts).await {
                Err(error) if too_long(&error) && at + 1 < limits.len() => {}
                reply => return sheet::read(&self.corrections, point, request, &reply?),
            }
        }
        Err(schema_error("the facts do not fit the model".to_owned()))
    }

    pub(super) async fn post(
        &self,
        path: &str,
        request: &(impl Serialize + Sync),
        parts: &Parts,
    ) -> Result<Value, LlmError> {
        let asked = Instant::now();
        parts.asking();
        let reply = self.reply_to(path, request).await;
        parts.asked(asked.elapsed(), reply.as_ref().unwrap_or(&Value::Null));
        reply
    }

    async fn reply_to(
        &self,
        path: &str,
        request: &(impl Serialize + Sync),
    ) -> Result<Value, LlmError> {
        let http = HTTP
            .as_ref()
            .ok_or_else(|| LlmError::Transport("no HTTP client".to_owned()))?;
        let url = format!("{}{path}", self.url.trim().trim_end_matches('/'));
        let response = http
            .post(url)
            .json(request)
            .send()
            .await
            .map_err(|e| LlmError::Transport(e.without_url().to_string()))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| LlmError::Transport(e.without_url().to_string()))?;
        if status.is_client_error() && !NO_SHEETS_HERE.contains(&status.as_u16()) {
            return Err(schema_error(format!(
                "the local model refused the question (HTTP {}): {body}",
                status.as_u16()
            )));
        }
        if !status.is_success() {
            return Err(LlmError::Http {
                status: status.as_u16(),
            });
        }
        let reply: Value = serde_json::from_str(&body)?;
        match reply["model"].as_str() {
            Some(runs) if runs != self.served_as => Err(LlmError::Transport(format!(
                "the server runs {runs}, and {} was asked for",
                self.served_as
            ))),
            _ => Ok(reply),
        }
    }

    fn answered(
        &self,
        body: Value,
        read: BTreeMap<String, Read>,
        latency_ms: Option<i32>,
        parts_ms: &Value,
    ) -> Answered {
        let tokens = read.values().map(|r| r.tokens).sum();
        let raw: Map<String, Value> = read
            .iter()
            .map(|(key, r)| (key.clone(), r.raw.clone()))
            .collect();
        let answers: BTreeMap<String, Answer> =
            read.into_iter().map(|(key, r)| (key, r.answer)).collect();
        let call = CallResult {
            outcome: "ok",
            response_raw: Some(Value::Object(raw).to_string()),
            answers: serde_json::to_value(&answers).ok(),
            served_model: Some(self.recorded_as.clone()),
            provider: Some(PROVIDER.to_owned()),
            usage: Some(json!({
                "input_tokens": tokens,
                "output_tokens": answers.len(),
                "parts_ms": parts_ms,
            })),
            cost_usd: Some(0.0),
            latency_ms,
            http_status: Some(200),
            ..CallResult::default()
        };
        let response = DecisionResponse {
            model: self.recorded_as.clone(),
            answers,
            usage: CallUsage {
                prompt_tokens: Some(tokens),
                latency_ms,
                ..CallUsage::default()
            },
        };
        (body, call, Ok(response))
    }
}

pub(super) fn too_long(error: &LlmError) -> bool {
    matches!(error, LlmError::Schema(why)
        if ["context size", "too large to process"].iter().any(|said| why.to_string().contains(said)))
}
