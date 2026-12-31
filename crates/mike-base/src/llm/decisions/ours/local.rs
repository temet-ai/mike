use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

use reqwest::redirect::Policy;
use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::time::Instant;
use uuid::Uuid;

use super::fit;
use super::parts::Parts;
use super::routes::{Corrections, Lane};
use super::sheet::{self, Sheet};
use super::{Answered, outcome_of, reader};
use crate::analysis::embeddings::egress::is_loopback_url;
use crate::llm::decisions::record::CallResult;
use crate::llm::decisions::{Answer, DecisionRequest, DecisionResponse, schema_error};
use crate::llm::{CallUsage, LlmError};
use crate::settings::SettingsOverlay;

pub const PROVIDER: &str = "local";
const NO_SHEETS_HERE: [u16; 2] = [404, 501];
const PIECE_CHARS: usize = 1_500;
const SHEETS: &str = "/v1/systemone";

pub(super) static HTTP: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| {
    crate::http_client::builder("local-decisions")
        .connect_timeout(CONNECT_WITHIN)
        .redirect(Policy::none())
        .pool_idle_timeout(None)
        .tcp_keepalive(KEPT_OPEN)
        .no_proxy()
        .build()
        .inspect_err(
            |error| tracing::error!(%error, "decisions: no HTTP client for the local model"),
        )
        .ok()
});

const CONNECT_WITHIN: Duration = Duration::from_millis(800);
const KEPT_OPEN: Duration = Duration::from_secs(30);

mod admission;
mod loading;

tokio::task_local! {
    static PROMPT: (Uuid, Instant);
}

pub fn prompt_trace() -> Option<(Uuid, Instant)> {
    PROMPT.try_with(|trace| *trace).ok()
}

pub async fn in_prompt<F: Future>(id: Uuid, end: Instant, call: F) -> F::Output {
    PROMPT.scope((id, end), call).await
}

fn deadline(started: Instant, within: Duration) -> (Uuid, Instant) {
    let end = started + within;
    match prompt_trace() {
        Some((id, limit)) => {
            let by = limit
                .checked_sub(Duration::from_millis(30))
                .unwrap_or(started);
            (id, end.min(by))
        }
        None => (Uuid::new_v4(), end),
    }
}

fn bare(url: &str) -> &str {
    url.trim().trim_end_matches('/')
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalModel {
    url: String,
    pub(super) served_as: String,
    recorded_as: String,
    may_leave: bool,
    pub(super) corrections: Corrections,
}

#[derive(Clone)]
pub(super) struct Read {
    pub answer: Answer,
    pub raw: Value,
    pub tokens: i32,
}

impl LocalModel {
    pub fn of(overlay: &SettingsOverlay) -> Self {
        let url = overlay.decisions_local_url.clone();
        let answers = reader::name_at(bare(&url));
        let answers = answers.unwrap_or_else(|| overlay.decisions_local_model.clone());
        Self {
            url,
            served_as: overlay.decisions_local_model.clone(),
            recorded_as: format!("{PROVIDER}/{answers}"),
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

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn revision(&self, point: &str) -> String {
        let reader =
            reader::name_at(self.address()).map_or_else(String::new, |by| format!("+{by}"));
        format!(
            "{}+{}{reader}",
            self.recorded_as,
            self.corrections.revision(point)
        )
    }

    pub async fn answer(
        &self,
        point: &str,
        request: &DecisionRequest,
        lane: Lane,
        within: Duration,
    ) -> Answered {
        let started = Instant::now();
        let (id, deadline) = deadline(started, within);
        let parts = Parts::new(id, lane);
        let body = serde_json::to_value(request).unwrap_or(Value::Null);
        let asked = if Instant::now() >= deadline {
            Ok(Err(LlmError::Timeout))
        } else {
            let answers = self.readings(point, request, lane, &parts);
            tokio::time::timeout_at(deadline, answers).await
        };
        let took = started.elapsed();
        let latency_ms = i32::try_from(took.as_millis()).ok();
        let (outcome, result) = match asked {
            Ok(Ok(read)) if Instant::now() < deadline => {
                return self.answered(
                    body,
                    read,
                    parts.reader(),
                    latency_ms,
                    &parts.adding_up_to(took),
                );
            }
            Ok(Err(error)) => (outcome_of(&error), error),
            Ok(Ok(_)) | Err(_) => ("timeout", LlmError::Timeout),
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

    fn address(&self) -> &str {
        bare(&self.url)
    }

    fn may_ask(&self) -> bool {
        self.may_leave || is_loopback_url(&self.url)
    }

    async fn readings(
        &self,
        point: &str,
        request: &DecisionRequest,
        lane: Lane,
        parts: &Parts,
    ) -> Result<BTreeMap<String, Read>, LlmError> {
        if self.may_ask()
            && let Some(answers) = reader::answer(self.address(), point, request, parts).await
        {
            let answers = answers?;
            parts.answered_by(&answers.by);
            return Ok(answers.read);
        }
        parts.waiting();
        admission::ask(self, point, request, lane, parts).await
    }

    async fn every_question(
        &self,
        point: &str,
        request: &DecisionRequest,
        lane: Lane,
        parts: &Parts,
    ) -> Result<BTreeMap<String, Read>, LlmError> {
        if !self.may_ask() {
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
            match self.read(&sheet, parts).await {
                Err(error) if too_long(&error) && at + 1 < limits.len() => {}
                reply => return sheet::read(&self.corrections, point, request, &reply?),
            }
        }
        Err(fit::does_not_fit())
    }

    async fn read(&self, sheet: &Sheet, parts: &Parts) -> Result<Value, LlmError> {
        if parts.lane != Lane::Waited {
            for piece in sheet.pieces(PIECE_CHARS) {
                admission::stand_aside(parts).await;
                self.post(SHEETS, &piece, parts).await?;
            }
            admission::stand_aside(parts).await;
        }
        self.post(SHEETS, sheet, parts).await
    }

    pub(super) async fn post(
        &self,
        path: &str,
        request: &(impl Serialize + Sync),
        parts: &Parts,
    ) -> Result<Value, LlmError> {
        let body = serde_json::to_vec(request)?;
        let asked = Instant::now();
        parts.asking();
        let response = self.reply_to(path, parts.id, body).await;
        let wire_time = asked.elapsed();
        let reply = response.and_then(|(status, body)| self.decode(status, &body));
        parts.asked(wire_time, reply.as_ref().unwrap_or(&Value::Null));
        reply
    }

    async fn reply_to(
        &self,
        path: &str,
        request_id: Uuid,
        body: Vec<u8>,
    ) -> Result<(reqwest::StatusCode, String), LlmError> {
        let http = HTTP
            .as_ref()
            .ok_or_else(|| LlmError::Transport("no HTTP client".to_owned()))?;
        let url = format!("{}{path}", self.address());
        let response = http
            .post(url)
            .header("x-request-id", request_id.to_string())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|e| LlmError::Transport(e.without_url().to_string()))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| LlmError::Transport(e.without_url().to_string()))?;
        Ok((status, body))
    }

    fn decode(&self, status: reqwest::StatusCode, body: &str) -> Result<Value, LlmError> {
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
        let reply: Value = serde_json::from_str(body)?;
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
        reader: Option<String>,
        latency_ms: Option<i32>,
        parts_ms: &Value,
    ) -> Answered {
        let by = reader.map_or_else(|| self.recorded_as.clone(), |by| format!("{PROVIDER}/{by}"));
        let sent = parts_ms["joined_request_id"].is_null();
        let tokens = if sent {
            read.values().map(|r| r.tokens).sum()
        } else {
            0
        };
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
            served_model: Some(by.clone()),
            provider: Some(PROVIDER.to_owned()),
            usage: Some(json!({
                "input_tokens": tokens,
                "output_tokens": if sent { answers.len() } else { 0 },
                "parts_ms": parts_ms,
            })),
            cost_usd: Some(0.0),
            latency_ms,
            http_status: Some(200),
            ..CallResult::default()
        };
        let response = DecisionResponse {
            model: by,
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
