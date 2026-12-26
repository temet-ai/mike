use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::breaker::Breaker;
use super::deferred::Unrecorded;
use super::ours::Ours;
use super::ours::routes::asks_jev;
use super::record::CallResult;
use super::record::{Applied, DecisionContext, DecisionMode, DecisionSubject};
use super::{Answer, DecisionRequest, DecisionResponse, Question};
use crate::llm::model_ref::{ModelRef, Provider};
use crate::llm::{LlmCallContext, LlmError, OpenRouterClient};
use crate::session_state::actors::{self, Decision, Policy, Skip};
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;

pub const SKIPPED_PREFIX: &str = "left alone: ";

pub const INLINE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1200);

fn breaks(error: &crate::llm::LlmError) -> bool {
    matches!(
        error,
        crate::llm::LlmError::Timeout
            | crate::llm::LlmError::Transport(_)
            | crate::llm::LlmError::Http { .. }
    )
}

fn concerns_this_item_only(error: &crate::llm::LlmError) -> bool {
    matches!(
        error,
        crate::llm::LlmError::Schema(_) | crate::llm::LlmError::SessionCapReached { .. }
    )
}

#[derive(Clone)]
pub struct Decider {
    client: OpenRouterClient,
    ours: Option<Ours>,
    persist: PersistHandle,
    pub point: &'static str,
    pub mode: DecisionMode,
    policy: Option<&'static Policy>,
    actor: &'static str,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asked {
    pub record_id: Option<i64>,
    pub answers: BTreeMap<String, Answer>,
    pub expected: usize,
    pub error: Option<String>,
    pub this_item_only: bool,
    pub cost_usd: Option<f64>,
}

pub fn point_mode(toggle_on: bool, overlay: &SettingsOverlay, point: &str) -> Option<DecisionMode> {
    if !toggle_on {
        return None;
    }
    let mode = overlay
        .decisions_point_modes
        .get(point)
        .map_or("on", String::as_str);
    match mode {
        "on" => Some(DecisionMode::On),
        "shadow" => Some(DecisionMode::Shadow),
        _ => None,
    }
}

impl Decider {
    pub fn for_point(
        base: &OpenRouterClient,
        persist: &PersistHandle,
        toggle_on: bool,
        overlay: &SettingsOverlay,
        point: &'static str,
    ) -> Option<Self> {
        let mode = point_mode(toggle_on, overlay, point)?;
        Self::with_mode(base, persist, overlay, point, mode)
    }

    pub fn with_mode(
        base: &OpenRouterClient,
        persist: &PersistHandle,
        overlay: &SettingsOverlay,
        point: &'static str,
        mode: DecisionMode,
    ) -> Option<Self> {
        let ours = if asks_jev(&overlay.decisions_jev_points, point) {
            None
        } else {
            Some(Ours::at(
                point,
                &base.with_decision_store(persist.clone()),
                overlay,
            )?)
        };
        let client = super::decision_client(base, overlay)
            .ok()?
            .with_decision_store(persist.clone());
        if ours.is_none() && !client.has_api_key() {
            return None;
        }
        Some(Self {
            client,
            ours,
            persist: persist.clone(),
            point,
            mode,
            policy: None,
            actor: point,
        })
    }

    pub fn with_policy(mut self, policy: &'static Policy) -> Self {
        self.policy = Some(policy);
        self
    }

    pub fn with_actor(mut self, actor: &'static str) -> Self {
        self.actor = actor;
        self
    }

    pub fn screen(&self, subject: &DecisionSubject) -> Option<Skip> {
        let (Some(policy), Some(session_id)) = (self.policy, subject.session_id) else {
            return None;
        };
        match actors::decide_cached(Some(&self.persist), policy, session_id) {
            Decision::Act => None,
            Decision::Skip(skip) => Some(skip),
        }
    }

    fn client_for(&self, subject: &DecisionSubject) -> OpenRouterClient {
        self.client.with_call_context(
            LlmCallContext::for_session(subject.session_id, self.actor)
                .with_turn(subject.operator_turn_id),
        )
    }

    pub fn applies(&self) -> bool {
        self.mode == DecisionMode::On
    }

    pub fn inline(mut self) -> Self {
        self.client = self.client.with_timeout(INLINE_TIMEOUT);
        self.ours = self.ours.map(|ours| ours.inline(INLINE_TIMEOUT));
        self
    }

    pub fn model(&self) -> &str {
        self.ours
            .as_ref()
            .map_or_else(|| self.client.model(), Ours::model)
    }

    pub fn asks_jev(&self) -> bool {
        self.ours.is_none()
    }

    pub fn is_claude(&self) -> bool {
        ModelRef::parse(self.model()).provider == Provider::Claude
    }

    fn breaker(&self) -> Option<&'static Breaker> {
        match &self.ours {
            None => Some(&super::breaker::SHARED),
            Some(ours) => ours.breaker(),
        }
    }

    async fn answer(
        &self,
        client: &OpenRouterClient,
        request: &DecisionRequest,
    ) -> (Value, CallResult, Result<DecisionResponse, LlmError>) {
        match &self.ours {
            None => Box::pin(client.decide_unrecorded(request)).await,
            Some(ours) => Box::pin(ours.answer(request, client)).await,
        }
    }

    pub fn persist(&self) -> &PersistHandle {
        &self.persist
    }

    pub async fn ask(
        &self,
        question_set: &'static str,
        state: Value,
        questions: BTreeMap<String, Question>,
        subject: DecisionSubject,
        thresholds: Value,
    ) -> Asked {
        if let Some(skip) = self.screen(&subject) {
            return Asked::skipped(skip, questions.len());
        }
        let client = self.client_for(&subject);
        let (context, request) = self.prepare(question_set, state, questions, subject, thresholds);
        let expected = request.questions.len();
        let now = std::time::Instant::now();
        let _trial = match breaker_gate(self.breaker(), now, expected) {
            Ok(trial) => trial,
            Err(refused) => return refused,
        };
        let outcome = client
            .recorded(&request, &context, Box::pin(self.answer(&client, &request)))
            .await;
        self.settle(expected, outcome.record_id, outcome.result)
    }

    pub async fn ask_unrecorded(
        &self,
        question_set: &'static str,
        state: Value,
        questions: BTreeMap<String, Question>,
        subject: DecisionSubject,
        thresholds: Value,
    ) -> (Asked, Option<Unrecorded>) {
        if let Some(skip) = self.screen(&subject) {
            return (Asked::skipped(skip, questions.len()), None);
        }
        let client = self.client_for(&subject);
        let (context, request) = self.prepare(question_set, state, questions, subject, thresholds);
        let expected = request.questions.len();
        let now = std::time::Instant::now();
        let _trial = match breaker_gate(self.breaker(), now, expected) {
            Ok(trial) => trial,
            Err(refused) => return (refused, None),
        };
        let asked_at = chrono::Utc::now();
        let (body, call, result) = self.answer(&client, &request).await;
        let asked = self.settle(expected, None, result);
        let pending = Unrecorded {
            persist: self.persist.clone(),
            context,
            request,
            body,
            call,
            asked_at,
            fail_open: asked.failed(),
        };
        (asked, Some(pending))
    }

    fn settle(
        &self,
        expected: usize,
        record_id: Option<i64>,
        result: Result<DecisionResponse, LlmError>,
    ) -> Asked {
        if let Some(breaker) = self.breaker() {
            match &result {
                Ok(_) => breaker.succeeded(),
                Err(LlmError::Timeout) if self.ours.as_ref().is_some_and(Ours::is_waited_for) => {}
                Err(e) if breaks(e) => breaker.failed(std::time::Instant::now()),
                Err(_) => {}
            }
        }
        settled(expected, record_id, result)
    }

    fn prepare(
        &self,
        question_set: &'static str,
        state: Value,
        questions: BTreeMap<String, Question>,
        subject: DecisionSubject,
        thresholds: Value,
    ) -> (DecisionContext, DecisionRequest) {
        let mut context = DecisionContext::new(self.point, self.mode, question_set);
        context.subject = subject;
        context.thresholds = thresholds;
        let request = DecisionRequest {
            model: self.model().to_owned(),
            state,
            questions,
        };
        (context, request)
    }

    pub async fn mark(&self, asked: &Asked, composed: Value, applied: &'static str) {
        let Some(id) = asked.record_id else {
            return;
        };
        let mark = Applied {
            composed,
            applied,
            fail_open: asked.failed(),
        };
        if let Err(error) = super::store(&self.persist)
            .mark_decision_applied(id, &mark, None)
            .await
        {
            tracing::warn!(%error, record = id, point = self.point, "decisions: applied mark failed");
        }
    }

    pub async fn outcome(&self, asked: &Asked, label: &str, source: &str, evidence: Value) {
        if let Some(id) = asked.record_id {
            record_outcome(&self.persist, id, label, source, evidence).await;
        }
    }
}

fn breaker_gate(
    breaker: Option<&'static Breaker>,
    now: std::time::Instant,
    expected: usize,
) -> Result<Option<super::breaker::Trial<'static>>, Asked> {
    let Some(breaker) = breaker else {
        return Ok(None);
    };
    match breaker.gate(now) {
        super::breaker::Gate::Open { .. } => Err(Asked {
            expected,
            ..Asked::failed_with("decisions breaker open after repeated failures")
        }),
        super::breaker::Gate::Probe => Ok(Some(breaker.trial())),
        super::breaker::Gate::Closed => Ok(None),
    }
}

fn settled(
    expected: usize,
    record_id: Option<i64>,
    result: Result<DecisionResponse, LlmError>,
) -> Asked {
    match result {
        Ok(response) => answered_by(record_id, expected, response),
        Err(error) => Asked {
            record_id,
            expected,
            this_item_only: concerns_this_item_only(&error),
            ..Asked::failed_with(&error.to_string())
        },
    }
}

fn answered_by(
    record_id: Option<i64>,
    expected: usize,
    response: super::DecisionResponse,
) -> Asked {
    Asked {
        record_id,
        answers: response.answers,
        expected,
        cost_usd: response.usage.cost_usd,
        ..Asked::default()
    }
}

pub async fn record_outcome(
    persist: &PersistHandle,
    record_id: i64,
    label: &str,
    source: &str,
    evidence: Value,
) {
    if let Err(error) = super::store(persist)
        .insert_decision_outcome(record_id, label, source, &evidence)
        .await
    {
        tracing::warn!(%error, record = record_id, "decisions: outcome insert failed");
    }
}

impl Asked {
    pub fn skipped(skip: Skip, expected: usize) -> Self {
        Self {
            expected,
            error: Some(format!("{SKIPPED_PREFIX}{}", skip.as_str())),
            ..Self::default()
        }
    }

    pub fn failed_with(error: &str) -> Self {
        Self {
            error: Some(error.to_owned()),
            expected: 1,
            ..Self::default()
        }
    }

    pub fn answered(answers: BTreeMap<String, Answer>) -> Self {
        let expected = answers.len();
        Self {
            answers,
            expected,
            ..Self::default()
        }
    }

    pub fn failed(&self) -> bool {
        self.error.is_some()
            || self.answers.len() < self.expected
            || self.answers.values().any(Answer::is_refusal)
    }

    pub fn next_would_fail(&self) -> bool {
        self.error.is_some() && !self.this_item_only
    }

    pub fn noul(&self, question: &str) -> Option<f64> {
        self.answers.get(question).and_then(Answer::noul)
    }

    pub fn choice(&self, question: &str) -> Option<(&str, f64)> {
        match self.answers.get(question)? {
            Answer::Choice {
                choice,
                probabilities,
                confidence,
            } => {
                let p = probabilities
                    .get(choice)
                    .copied()
                    .or(*confidence)
                    .unwrap_or(1.0);
                Some((choice.as_str(), p))
            }
            _ => None,
        }
    }

    pub fn score(&self, question: &str) -> Option<f64> {
        match self.answers.get(question)? {
            Answer::Score { score, .. } => Some(*score),
            _ => None,
        }
    }

    pub fn composed(&self, verdict: Value) -> Value {
        json!({ "verdict": verdict, "answers": self.answers, "error": self.error })
    }
}

pub fn noul(instructions: &str, yes: &str, no: &str) -> Question {
    Question::Noul {
        instructions: instructions.to_owned(),
        criteria: super::NoulCriteria {
            yes: yes.to_owned(),
            no: no.to_owned(),
        },
    }
}

pub fn noul_shaped(instructions: Value, criteria: Option<Value>) -> Question {
    Question::NoulShaped {
        instructions,
        criteria,
    }
}

pub fn choice(instructions: &str, options: &[(&str, &str)]) -> Question {
    Question::Choice {
        instructions: instructions.to_owned(),
        criteria: options
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    }
}

#[cfg(test)]
#[path = "point_tests.rs"]
mod tests;
