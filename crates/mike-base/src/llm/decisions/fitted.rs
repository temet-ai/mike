use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;

use super::learning::served::Served;

use super::learning::{self, Learned};
use super::ours::Answered;
use super::record::CallResult;
use super::trace::{AnswerRow, answer_row};
use super::{Answer, DecisionRequest, DecisionResponse, Question};
use crate::llm::CallUsage;

pub const LEARNED: &str = "local/learned";

#[derive(Debug, Clone, Default)]
pub struct Fitted {
    answers: BTreeMap<String, Learned>,
    started: Option<Instant>,
    lookup_us: u64,
    overridden: OnceLock<Vec<AnswerRow>>,
}

fn micros(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_nanos().div_ceil(1_000)).unwrap_or(u64::MAX)
}

impl Fitted {
    pub fn of(
        point: &str,
        variant: &str,
        state: &Value,
        questions: &BTreeMap<String, Question>,
    ) -> Self {
        Self::lookup(point, variant, state, questions, None)
    }

    pub(super) fn lookup(
        point: &str,
        variant: &str,
        state: &Value,
        questions: &BTreeMap<String, Question>,
        candidate: Option<&Arc<Served>>,
    ) -> Self {
        let started = Instant::now();
        let answers = learning::answer::with_candidate(point, variant, state, questions, candidate);
        Self {
            answers,
            started: Some(started),
            lookup_us: micros(started.elapsed()),
            overridden: OnceLock::new(),
        }
    }

    pub(super) fn include_context(&mut self, start: Instant) {
        self.started = Some(start);
    }

    fn timed(
        &self,
        (body, mut call, mut result): Answered,
        residual: Option<(usize, Duration)>,
    ) -> Answered {
        let Some(started) = self.started else {
            return (body, call, result);
        };
        let elapsed_us = micros(started.elapsed());
        let (remaining, fallback) = residual.unwrap_or_default();
        let fallback_us = micros(fallback);
        let time = i32::try_from(elapsed_us.div_ceil(1000)).ok();
        let usage = call.usage.get_or_insert_with(|| json!({}));
        if residual.is_none()
            && let Some((id, _)) = super::ours::local::prompt_trace()
        {
            usage["parts_ms"] = json!({"request_id": id});
        }
        if let Some(fields) = usage.as_object_mut() {
            fields.insert("fit_timing".into(), json!({
                "elapsed_us": elapsed_us, "lookup_us": self.lookup_us,
                "full_fallback": residual.is_some(),
                "fallback_us": fallback_us, "remaining": remaining, "decided": self.decided().count(),
            }));
            if let Some(parts) = fields.get_mut("parts_ms").and_then(Value::as_object_mut) {
                parts.insert(
                    "fit".into(),
                    json!(elapsed_us.saturating_sub(fallback_us) as f64 / 1000.0),
                );
            }
        }
        call.latency_ms = time;
        if let Ok(response) = &mut result {
            response.usage.latency_ms = time;
        }
        (body, call, result)
    }

    pub(super) fn after_fallback(
        &self,
        answer: Answered,
        remaining: usize,
        fallback: Duration,
    ) -> Answered {
        let combined = if self.is_empty() {
            answer
        } else {
            self.beside(answer)
        };
        self.timed(combined, Some((remaining, fallback)))
    }

    #[cfg(test)]
    pub fn given(fits: BTreeMap<String, Learned>) -> Self {
        Self {
            answers: fits,
            started: Some(Instant::now()),
            lookup_us: 0,
            overridden: OnceLock::new(),
        }
    }

    fn decided(&self) -> impl Iterator<Item = (&String, &Learned)> {
        self.answers.iter().filter(|(_, fit)| fit.decides)
    }

    pub fn decides(&self, question_key: &str) -> bool {
        self.answers
            .get(question_key)
            .is_some_and(|fit| fit.decides)
    }

    pub fn answers(&self) -> BTreeMap<String, Answer> {
        self.decided()
            .map(|(key, fit)| (key.clone(), fit.answer.clone()))
            .collect()
    }

    pub fn answers_all(&self, questions: &BTreeMap<String, Question>) -> bool {
        !questions.is_empty() && questions.keys().all(|key| self.decides(key))
    }

    pub fn alone(&self, request: &DecisionRequest) -> Answered {
        let answers = self.answers();
        let call = CallResult {
            outcome: "ok",
            answers: serde_json::to_value(&answers).ok(),
            served_model: Some(LEARNED.to_owned()),
            provider: Some("learned".to_owned()),
            usage: Some(json!({ "artifacts": self.digests() })),
            cost_usd: Some(0.0),
            ..CallResult::default()
        };
        let response = DecisionResponse {
            model: LEARNED.to_owned(),
            answers,
            usage: CallUsage::default(),
        };
        let body =
            json!({ "model": LEARNED, "state": request.state, "questions": request.questions });
        self.timed((body, call, Ok(response)), None)
    }

    fn digests(&self) -> Vec<&str> {
        let mut digests: Vec<&str> = self.decided().map(|(_, fit)| fit.digest.as_str()).collect();
        digests.sort_unstable();
        digests.dedup();
        digests
    }

    pub fn is_empty(&self) -> bool {
        self.decided().next().is_none()
    }

    pub fn beside(&self, (body, mut call, mut result): Answered) -> Answered {
        if let Ok(response) = &mut result {
            self.overridden.get_or_init(|| {
                self.decided()
                    .filter_map(|(key, _)| {
                        let original = response.answers.get(key)?;
                        Some(AnswerRow {
                            decides: false,
                            set_aside_by: Some("fitted_answer"),
                            ..answer_row(key, "local_model", original)
                        })
                    })
                    .collect()
            });
            response.answers.extend(self.answers());
            call.answers = serde_json::to_value(&response.answers).ok();
        }
        (body, call, result)
    }

    pub fn rows(&self) -> Vec<AnswerRow> {
        self.answers
            .iter()
            .map(|(key, fit)| AnswerRow::learned(key, fit))
            .chain(self.overridden.get().into_iter().flatten().cloned())
            .collect()
    }

    pub(super) fn looked_up(&self) -> (&BTreeMap<String, Learned>, u64) {
        (&self.answers, self.lookup_us)
    }
}
