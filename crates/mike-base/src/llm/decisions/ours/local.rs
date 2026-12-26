use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use reqwest::redirect::Policy;
use serde_json::{Map, Value, json};
use tokio::sync::{Semaphore, SemaphorePermit};

use super::prompt::{self, Asks};
use super::routes::{Corrections, Lane};
use super::{Answered, outcome_of};
use crate::analysis::embeddings::egress::is_loopback_url;
use crate::llm::decisions::record::CallResult;
use crate::llm::decisions::{Answer, DecisionRequest, DecisionResponse, schema_error};
use crate::llm::{CallUsage, LlmError};
use crate::settings::SettingsOverlay;

pub const PROVIDER: &str = "local";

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
    served_as: String,
    recorded_as: String,
    may_leave: bool,
    corrections: Corrections,
}

struct Read {
    answer: Answer,
    raw: Value,
    tokens: i32,
}

impl LocalModel {
    pub fn of(overlay: &SettingsOverlay) -> Self {
        Self {
            url: overlay.decisions_local_url.clone(),
            served_as: overlay.decisions_local_model.clone(),
            recorded_as: format!("{PROVIDER}/{}", overlay.decisions_local_model),
            may_leave: overlay.semantic_allow_remote_embedding,
            corrections: Corrections::of_setting(&overlay.decisions_local_corrections),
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
        let asked = match self.turn_in(lane, within).await {
            Ok(_turn) => {
                tokio::time::timeout(within, self.every_question(point, request, lane)).await
            }
            Err(busy) => Ok(Err(busy)),
        };
        let latency_ms = i32::try_from(started.elapsed().as_millis()).ok();
        let (outcome, result) = match asked {
            Ok(Ok(read)) => return self.answered(body, read, latency_ms),
            Ok(Err(error)) => (outcome_of(&error), error),
            Err(_) => ("timeout", LlmError::Timeout),
        };
        let call = CallResult {
            outcome,
            error: Some(result.to_string()),
            served_model: Some(self.recorded_as.clone()),
            provider: Some(PROVIDER.to_owned()),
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
    ) -> Result<BTreeMap<String, Read>, LlmError> {
        if !self.may_leave && !is_loopback_url(&self.url) {
            return Err(LlmError::Transport(
                "the local model is on another machine and semantic.allow_remote_embedding is off"
                    .to_owned(),
            ));
        }
        let state = prompt::stored_text(&request.state);
        let mut read = BTreeMap::new();
        for (key, question) in &request.questions {
            let (user, asks) = prompt::user(&state, question)?;
            let reply = self.post(&user, lane).await?;
            read.insert(
                key.clone(),
                read_reply(&self.corrections, (point, key), asks, &reply)?,
            );
        }
        Ok(read)
    }

    async fn post(&self, user: &str, lane: Lane) -> Result<Value, LlmError> {
        let http = HTTP
            .as_ref()
            .ok_or_else(|| LlmError::Transport("no HTTP client".to_owned()))?;
        let url = format!(
            "{}/v1/chat/completions",
            self.url.trim().trim_end_matches('/')
        );
        let response = http
            .post(url)
            .json(&prompt::request(&self.served_as, lane.slot(), user))
            .send()
            .await
            .map_err(|e| LlmError::Transport(e.without_url().to_string()))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| LlmError::Transport(e.without_url().to_string()))?;
        if status.is_client_error() {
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
            usage: Some(json!({ "input_tokens": tokens, "output_tokens": answers.len() })),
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

fn shares(reply: &Value, same: impl Fn(&str) -> Option<usize>, of: usize) -> Option<Vec<f64>> {
    let likely = reply
        .pointer("/choices/0/logprobs/content/0/top_logprobs")?
        .as_array()?;
    let mut shares = vec![0.0; of];
    for token in likely {
        let (Some(text), Some(logprob)) = (token["token"].as_str(), token["logprob"].as_f64())
        else {
            continue;
        };
        if let Some(at) = same(text.trim()) {
            shares[at] += logprob.exp();
        }
    }
    let all: f64 = shares.iter().sum();
    (all > 0.0 && all.is_finite()).then(|| shares.iter().map(|share| share / all).collect())
}

fn read_reply(
    corrections: &Corrections,
    (point, key): (&str, &str),
    asks: Asks,
    reply: &Value,
) -> Result<Read, LlmError> {
    let nothing = || schema_error(format!("no answer to `{key}` among the likely tokens"));
    let tokens = reply["usage"]["prompt_tokens"]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(0);
    let (answer, raw) = match asks {
        Asks::YesOrNo => {
            let of = |text: &str| match text.to_ascii_lowercase().as_str() {
                "yes" => Some(0),
                "no" => Some(1),
                _ => None,
            };
            let yes = shares(reply, of, 2).ok_or_else(nothing)?[0];
            let answer = Answer::Noul {
                noul: corrections.yes(point, key, yes),
                confidence: None,
            };
            (answer, json!({ "yes": yes }))
        }
        Asks::OneOf(options) => {
            let of = |text: &str| {
                (0..options.len()).find(|at| {
                    prompt::letter(*at).is_some_and(|letter| {
                        text.len() == letter.len_utf8() && text.starts_with(letter)
                    })
                })
            };
            let found = shares(reply, of, options.len()).ok_or_else(nothing)?;
            let read: BTreeMap<String, f64> = options.into_iter().zip(found).collect();
            let raw = json!(read);
            let probabilities = corrections.choice(point, key, read);
            let choice = probabilities
                .iter()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(option, _)| option.clone())
                .ok_or_else(nothing)?;
            let answer = Answer::Choice {
                choice,
                probabilities,
                confidence: None,
            };
            (answer, raw)
        }
    };
    Ok(Read {
        answer,
        raw,
        tokens,
    })
}
