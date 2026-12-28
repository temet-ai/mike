use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::ours::{Answered, routes};
use super::record::CallResult;
use super::{Answer, DecisionRequest, DecisionResponse, Question, schema_error};
use crate::llm::{CallUsage, LlmError};
use crate::settings::SettingsOverlay;
use crate::settings::meta_decisions::DEFAULT_LOCAL_URL;

pub const PATH: &str = "/typed-answers";
pub const LOADED_PATH: &str = "/typed-answers/loaded";
const WITHIN_MS: &str = "?within_ms=";
const LOADS_FIRST: &str = "#loads-first";

pub fn answer_from(overlay: &mut SettingsOverlay, server: &str) {
    overlay.decisions_local_url = format!("{server}{PATH}");
}

pub fn answer_within(overlay: &mut SettingsOverlay, limit: Duration) {
    let url = &mut overlay.decisions_local_url;
    url.push_str(WITHIN_MS);
    url.push_str(&limit.as_millis().to_string());
}

pub fn overlay(server: &str) -> SettingsOverlay {
    let mut overlay = SettingsOverlay::default();
    answer_from(&mut overlay, server);
    overlay
}

pub fn overlay_that_loads_first(server: &str) -> SettingsOverlay {
    let mut overlay = overlay(server);
    overlay.decisions_local_url.push_str(LOADS_FIRST);
    overlay
}

#[derive(Clone)]
pub(super) struct TypedStub {
    url: String,
    model: String,
    pub(super) within: Duration,
}

impl TypedStub {
    pub(super) fn of(overlay: &SettingsOverlay, point: &str) -> Option<Self> {
        let url = &overlay.decisions_local_url;
        if url != DEFAULT_LOCAL_URL && !url.contains(PATH) {
            return None;
        }
        let limit = url
            .split_once(WITHIN_MS)
            .and_then(|(_, ms)| ms.parse().ok());
        Some(Self {
            url: url.clone(),
            model: format!("local/{}", overlay.decisions_local_model),
            within: limit.map_or_else(|| routes::lane(point).within(), Duration::from_millis),
        })
    }

    pub(super) async fn answer(&self, asked: &DecisionRequest) -> Answered {
        let started = Instant::now();
        let body = serde_json::to_value(asked).unwrap_or(Value::Null);
        let result = tokio::time::timeout(self.within, self.post(&body))
            .await
            .unwrap_or(Err(LlmError::Timeout))
            .and_then(|reply| read(&reply, asked));
        let latency_ms = i32::try_from(started.elapsed().as_millis()).ok();
        let call = CallResult {
            outcome: outcome_of(&result),
            error: result.as_ref().err().map(ToString::to_string),
            answers: result.as_ref().ok().map(|answers| json!(answers)),
            served_model: Some(self.model.clone()),
            provider: Some("local".to_owned()),
            latency_ms,
            ..CallResult::default()
        };
        let response = result.map(|answers| DecisionResponse {
            model: self.model.clone(),
            answers,
            usage: CallUsage {
                latency_ms,
                ..CallUsage::default()
            },
        });
        (body, call, response)
    }

    pub(super) async fn has_loaded(&self, limit: Duration) -> bool {
        let Some(url) = self.url.strip_suffix(LOADS_FIRST) else {
            return true;
        };
        let Ok(http) = crate::http_client::builder("typed-stub").build() else {
            return false;
        };
        let url = url.replace(PATH, LOADED_PATH);
        tokio::time::timeout(limit, http.get(url).send())
            .await
            .is_ok_and(|reply| reply.is_ok())
    }

    async fn post(&self, body: &Value) -> Result<Value, LlmError> {
        if self.url == DEFAULT_LOCAL_URL {
            return Err(LlmError::Transport(
                "this test names no server for its decisions".to_owned(),
            ));
        }
        let failed = |error: reqwest::Error| LlmError::Transport(error.without_url().to_string());
        let reply = crate::http_client::builder("typed-stub")
            .build()
            .map_err(failed)?
            .post(&self.url)
            .json(body)
            .send()
            .await
            .map_err(failed)?;
        let status = reply.status();
        if status.is_client_error() {
            return Err(schema_error(format!("refused (HTTP {status})")));
        }
        if !status.is_success() {
            return Err(LlmError::Http {
                status: status.as_u16(),
            });
        }
        Ok(serde_json::from_str(&reply.text().await.map_err(failed)?)?)
    }
}

fn outcome_of<T>(result: &Result<T, LlmError>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(LlmError::Timeout) => "timeout",
        Err(LlmError::Http { .. }) => "http_error",
        Err(LlmError::Schema(_)) => "schema_error",
        Err(_) => "transport_error",
    }
}

fn was_offered(answer: &Answer, question: &Question) -> bool {
    match (answer, question) {
        (Answer::Choice { choice, .. }, Question::Choice { criteria, .. }) => {
            criteria.contains_key(choice)
        }
        _ => true,
    }
}

fn read(reply: &Value, asked: &DecisionRequest) -> Result<BTreeMap<String, Answer>, LlmError> {
    let mut answers: BTreeMap<String, Answer> = serde_json::from_value(reply["answers"].clone())?;
    asked
        .questions
        .iter()
        .map(|(key, question)| {
            let answer = answers
                .remove(key)
                .filter(|answer| was_offered(answer, question))
                .ok_or_else(|| schema_error(format!("no usable answer to `{key}`")))?;
            Ok((key.clone(), answer))
        })
        .collect()
}
