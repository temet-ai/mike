use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::deferred::Unrecorded;
use super::record::{Applied, DecisionContext, DecisionMode, DecisionSubject};
use super::{Answer, DecisionRequest, Question};
use crate::llm::{LlmCallContext, OpenRouterClient};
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
        let client = super::decision_client(base, overlay)
            .ok()?
            .with_decision_store(persist.clone());
        Some(Self {
            client,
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
        self
    }

    pub fn model(&self) -> &str {
        self.client.model()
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
        let _trial = match breaker_gate(now, expected) {
            Ok(trial) => trial,
            Err(refused) => return refused,
        };
        let outcome = client.decide(&request, &context).await;
        settle(now, expected, outcome.record_id, outcome.result)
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
        let _trial = match breaker_gate(now, expected) {
            Ok(trial) => trial,
            Err(refused) => return (refused, None),
        };
        let asked_at = chrono::Utc::now();
        let (body, call, result) = client.decide_unrecorded(&request).await;
        let asked = settle(now, expected, None, result);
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
            model: self.client.model().to_owned(),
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
    now: std::time::Instant,
    expected: usize,
) -> Result<Option<super::breaker::Trial<'static>>, Asked> {
    match super::breaker::SHARED.gate(now) {
        super::breaker::Gate::Open { .. } => Err(Asked {
            expected,
            ..Asked::failed_with("decisions breaker open after repeated Jev failures")
        }),
        super::breaker::Gate::Probe => Ok(Some(super::breaker::SHARED.trial())),
        super::breaker::Gate::Closed => Ok(None),
    }
}

fn settle(
    now: std::time::Instant,
    expected: usize,
    record_id: Option<i64>,
    result: Result<super::DecisionResponse, crate::llm::LlmError>,
) -> Asked {
    match &result {
        Ok(_) => super::breaker::SHARED.succeeded(),
        Err(e) if breaks(e) => super::breaker::SHARED.failed(now),
        Err(_) => {}
    }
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
mod tests {
    use super::*;

    fn overlay_with(point: &str, mode: &str) -> SettingsOverlay {
        let mut o = SettingsOverlay::default();
        o.decisions_point_modes
            .insert(point.to_owned(), mode.to_owned());
        o
    }

    #[test]
    fn point_mode_toggle_off_is_none_for_every_mode() {
        let o = overlay_with("turn_judge", "on");
        assert_eq!(point_mode(false, &o, "turn_judge"), None);
    }

    #[test]
    fn point_mode_defaults_to_on_and_honours_shadow_and_off() {
        let d = SettingsOverlay::default();
        assert_eq!(point_mode(true, &d, "turn_judge"), Some(DecisionMode::On));
        let s = overlay_with("turn_judge", "shadow");
        assert_eq!(
            point_mode(true, &s, "turn_judge"),
            Some(DecisionMode::Shadow)
        );
        let off = overlay_with("turn_judge", "off");
        assert_eq!(point_mode(true, &off, "turn_judge"), None);
    }

    #[test]
    fn asked_failed_on_error_missing_answer_or_refusal() {
        assert!(Asked::failed_with("timeout").failed());
        let mut a = Asked::answered(BTreeMap::from([(
            "q".to_owned(),
            Answer::Noul {
                noul: 0.9,
                confidence: None,
            },
        )]));
        assert!(!a.failed());
        assert_eq!(a.noul("q"), Some(0.9));
        a.expected = 2;
        assert!(a.failed());
        let r = Asked::answered(BTreeMap::from([("q".to_owned(), Answer::Refusal)]));
        assert!(r.failed());
    }

    #[test]
    fn settle_failure_of_one_item_leaves_the_next_worth_asking() {
        use crate::llm::LlmError;
        let settled = |error| settle(std::time::Instant::now(), 1, None, Err(error));
        let unreadable = settled(LlmError::Schema(
            <serde_json::Error as serde::de::Error>::custom("no answer"),
        ));
        assert!(unreadable.failed() && !unreadable.next_would_fail());
        let capped = settled(LlmError::SessionCapReached {
            session_id: 1,
            calls: 500,
            cap: 500,
        });
        assert!(capped.failed() && !capped.next_would_fail());
        assert!(settled(LlmError::Timeout).next_would_fail());
        assert!(settled(LlmError::RateLimited { limit: 30 }).next_would_fail());
    }

    #[test]
    fn asked_choice_reads_the_chosen_probability() {
        let a = Asked::answered(BTreeMap::from([(
            "pick".to_owned(),
            Answer::Choice {
                choice: "b".to_owned(),
                probabilities: BTreeMap::from([("a".to_owned(), 0.2), ("b".to_owned(), 0.8)]),
                confidence: None,
            },
        )]));
        assert_eq!(a.choice("pick"), Some(("b", 0.8)));
        assert_eq!(a.choice("other"), None);
    }

    #[test]
    fn answered_by_reported_cost_carries_the_cost_on_the_asked() {
        let response = super::super::DecisionResponse {
            model: "typesafe/jev-1.14".to_owned(),
            answers: BTreeMap::new(),
            usage: crate::llm::CallUsage {
                cost_usd: Some(0.000_072),
                ..crate::llm::CallUsage::default()
            },
        };
        let asked = answered_by(Some(7), 0, response);
        assert_eq!(asked.cost_usd, Some(0.000_072));
        assert_eq!(asked.record_id, Some(7));
    }
}
