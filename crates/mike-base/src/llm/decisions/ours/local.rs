use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use reqwest::redirect::Policy;
use serde_json::{Map, Value, json};
use tokio::sync::{Semaphore, SemaphorePermit};

use super::fit;
use super::parts::Parts;
use super::prompt::{self, Asks};
use super::routes::{Corrections, Lane};
use super::together::{self, Together};
use super::{Answered, outcome_of};
use crate::analysis::embeddings::egress::is_loopback_url;
use crate::llm::decisions::record::CallResult;
use crate::llm::decisions::{Answer, DecisionRequest, DecisionResponse, Question, schema_error};
use crate::llm::{CallUsage, LlmError};
use crate::settings::SettingsOverlay;

pub const PROVIDER: &str = "local";
const NEITHER: [&str; 3] = ["none", "new", "unknown"];
const LEAST_FOR_THE_FACTS: usize = 1_500;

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
        if let Some(together) =
            Together::of(point, request).filter(|asked| asked.measured_in(&self.corrections))
        {
            match self.all_at_once(&together, lane, parts).await {
                Err(LlmError::Schema(why)) => {
                    tracing::warn!(%why, point, "decisions: the questions are asked one by one");
                }
                done => return done,
            }
        }
        for (at, chars) in fit::CHARS.iter().enumerate() {
            match self
                .questions_within((point, *chars), request, lane, parts)
                .await
            {
                Err(error) if too_long(&error) && at + 1 < fit::CHARS.len() => {}
                done => return done,
            }
        }
        Err(schema_error("the facts do not fit the model".to_owned()))
    }

    async fn all_at_once(
        &self,
        together: &Together,
        lane: Lane,
        parts: &Parts,
    ) -> Result<BTreeMap<String, Read>, LlmError> {
        let reply = self
            .post(&together.request(&self.served_as, lane.slot()), parts)
            .await?;
        let mut tokens = tokens_read(&reply);
        let read = together.read(&reply)?;
        Ok(read
            .into_iter()
            .map(|(key, yes)| {
                let answer = Answer::Noul {
                    noul: self
                        .corrections
                        .yes(together::POINT, &together::measured_as(&key), yes),
                    confidence: None,
                };
                let raw = json!({ "yes": yes });
                let tokens = std::mem::take(&mut tokens);
                (
                    key,
                    Read {
                        answer,
                        raw,
                        tokens,
                    },
                )
            })
            .collect())
    }

    async fn questions_within(
        &self,
        (point, chars): (&str, usize),
        request: &DecisionRequest,
        lane: Lane,
        parts: &Parts,
    ) -> Result<BTreeMap<String, Read>, LlmError> {
        let asked: Vec<(&String, Vec<Question>)> = request
            .questions
            .iter()
            .map(|(key, question)| (key, in_rounds(question)))
            .collect();
        let mut beside = 0;
        for round in asked.iter().flat_map(|(_, rounds)| rounds) {
            beside = beside.max(prompt::user("", round)?.0.chars().count());
        }
        let room = chars.saturating_sub(beside).max(LEAST_FOR_THE_FACTS);
        let state = fit::within(&request.state, room, prompt::stored_text);
        let mut read = BTreeMap::new();
        for (key, rounds) in asked {
            let answer = self
                .one_question((point, key), &state, rounds, (lane, parts))
                .await?;
            read.insert(key.clone(), answer);
        }
        Ok(read)
    }

    async fn one_question(
        &self,
        named: (&str, &str),
        state: &str,
        mut rounds: Vec<Question>,
        by: (Lane, &Parts),
    ) -> Result<Read, LlmError> {
        if rounds.len() > 1 {
            let mut winners = BTreeMap::new();
            let mut asks = String::new();
            for round in rounds {
                let won = self.put(named, state, &round, by).await?;
                if let (
                    Question::Choice {
                        instructions,
                        criteria,
                    },
                    Answer::Choice { choice, .. },
                ) = (round, won.answer)
                {
                    winners.extend(
                        criteria
                            .iter()
                            .filter(|(key, _)| NEITHER.contains(&key.as_str()))
                            .map(|(k, v)| (k.clone(), v.clone())),
                    );
                    winners.extend(
                        criteria
                            .get_key_value(&choice)
                            .map(|(k, v)| (k.clone(), v.clone())),
                    );
                    asks = instructions;
                }
            }
            rounds = vec![Question::Choice {
                instructions: asks,
                criteria: winners,
            }];
        }
        match rounds.pop() {
            Some(last) => self.put(named, state, &last, by).await,
            None => Err(schema_error("a question without a round".to_owned())),
        }
    }

    async fn put(
        &self,
        named: (&str, &str),
        state: &str,
        question: &Question,
        (lane, parts): (Lane, &Parts),
    ) -> Result<Read, LlmError> {
        let (user, asks) = prompt::user(state, question)?;
        let reply = self
            .post(&prompt::request(&self.served_as, lane.slot(), &user), parts)
            .await?;
        read_reply(&self.corrections, named, asks, &reply)
    }

    async fn post(&self, request: &Value, parts: &Parts) -> Result<Value, LlmError> {
        let asked = Instant::now();
        parts.asking();
        let reply = self.reply_to(request).await;
        parts.asked(asked.elapsed(), reply.as_ref().unwrap_or(&Value::Null));
        reply
    }

    async fn reply_to(&self, request: &Value) -> Result<Value, LlmError> {
        let http = HTTP
            .as_ref()
            .ok_or_else(|| LlmError::Transport("no HTTP client".to_owned()))?;
        let url = format!(
            "{}/v1/chat/completions",
            self.url.trim().trim_end_matches('/')
        );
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

fn too_long(error: &LlmError) -> bool {
    matches!(error, LlmError::Schema(why) if why.to_string().contains("context size"))
}

fn in_rounds(question: &Question) -> Vec<Question> {
    match question {
        Question::Choice {
            instructions,
            criteria,
        } if criteria.len() > prompt::MOST_OPTIONS => {
            let (neither, options): (Vec<_>, Vec<_>) = criteria
                .iter()
                .partition(|(key, _)| NEITHER.contains(&key.as_str()));
            options
                .chunks(prompt::MOST_OPTIONS - neither.len())
                .map(|part| Question::Choice {
                    instructions: instructions.clone(),
                    criteria: part
                        .iter()
                        .chain(&neither)
                        .map(|(k, v)| ((*k).clone(), (*v).clone()))
                        .collect(),
                })
                .collect()
        }
        other => vec![other.clone()],
    }
}

fn tokens_read(reply: &Value) -> i32 {
    reply["usage"]["prompt_tokens"]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(0)
}

fn letters(of: usize) -> impl Fn(&str) -> Option<usize> {
    move |text| {
        (0..of).find(|at| {
            prompt::letter(*at)
                .is_some_and(|letter| text.len() == letter.len_utf8() && text.starts_with(letter))
        })
    }
}

fn read_reply(
    corrections: &Corrections,
    (point, key): (&str, &str),
    asks: Asks,
    reply: &Value,
) -> Result<Read, LlmError> {
    let nothing = || schema_error(format!("no answer to `{key}` among the likely tokens"));
    let tokens = tokens_read(reply);
    let first = &reply["choices"][0]["logprobs"]["content"][0];
    let (answer, raw) = match asks {
        Asks::YesOrNo => {
            let yes = prompt::shares(first, prompt::yes_no, 2).ok_or_else(nothing)?[0];
            let answer = Answer::Noul {
                noul: corrections.yes(point, key, yes),
                confidence: None,
            };
            (answer, json!({ "yes": yes }))
        }
        Asks::OneOf(options) => {
            let found =
                prompt::shares(first, letters(options.len()), options.len()).ok_or_else(nothing)?;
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
        Asks::Level(levels) => {
            let found = prompt::shares(first, letters(levels), levels).ok_or_else(nothing)?;
            let score = found.iter().enumerate().map(|(at, p)| at as f64 * p).sum();
            let probabilities: BTreeMap<String, f64> = found
                .iter()
                .enumerate()
                .map(|(at, p)| (at.to_string(), *p))
                .collect();
            let raw = json!(probabilities);
            let answer = Answer::Score {
                score,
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
