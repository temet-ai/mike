use std::collections::BTreeMap;
use std::pin::Pin;

use serde_json::Value;

use super::asked::settled;
pub use super::asked::{Asked, SKIPPED_PREFIX};
use super::breaker::SHARED;
use super::deferred::Unrecorded;
use super::fitted::{Fitted, LEARNED};
use super::learning;
use super::ours::{Answered, Ours};
use super::record::{Applied, DecisionContext, DecisionMode, DecisionSubject};
use super::recorded::recorded;
use super::trace::{self, Asking, Draft, ItemEffect};
use super::{DecisionRequest, DecisionResponse, Question};
use crate::llm::LlmError;
use crate::session_state::actors::{self, Decision, Policy, Skip};
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;

pub const INLINE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(2500);

fn breaks(error: &crate::llm::LlmError) -> bool {
    matches!(
        error,
        crate::llm::LlmError::Timeout
            | crate::llm::LlmError::Transport(_)
            | crate::llm::LlmError::Http { .. }
    )
}

type Answering<'a> = Pin<Box<dyn Future<Output = Answered> + Send + 'a>>;

#[derive(Clone)]
pub struct Decider {
    ours: Ours,
    #[cfg(any(test, feature = "test-seams"))]
    typed: Option<super::typed_stub::TypedStub>,
    persist: PersistHandle,
    pub point: &'static str,
    pub mode: DecisionMode,
    policy: Option<&'static Policy>,
    asks_fits: bool,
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
        persist: &PersistHandle,
        toggle_on: bool,
        overlay: &SettingsOverlay,
        point: &'static str,
    ) -> Option<Self> {
        let Some(mode) = point_mode(toggle_on, overlay, point) else {
            let off = if toggle_on { "point_off" } else { "layer_off" };
            trace::passed_over(persist, point, off, 1);
            return None;
        };
        Some(Self::with_mode(persist, overlay, point, mode))
    }

    pub fn with_mode(
        persist: &PersistHandle,
        overlay: &SettingsOverlay,
        point: &'static str,
        mode: DecisionMode,
    ) -> Self {
        Self {
            ours: Ours::at(point, overlay),
            #[cfg(any(test, feature = "test-seams"))]
            typed: super::typed_stub::TypedStub::of(overlay, point),
            persist: persist.clone(),
            point,
            mode,
            policy: None,
            asks_fits: true,
        }
    }

    #[must_use]
    pub fn without_fits(mut self) -> Self {
        self.asks_fits = false;
        self
    }

    #[must_use]
    pub fn one_answerer<'a>(
        &self,
        variant: &str,
        calls: impl Iterator<Item = (&'a Value, &'a BTreeMap<String, Question>)>,
    ) -> Self {
        if learning::answers_all(self.point, variant, calls) {
            self.clone()
        } else {
            self.clone().without_fits()
        }
    }

    pub fn with_policy(mut self, policy: &'static Policy) -> Self {
        self.policy = Some(policy);
        self
    }

    pub fn beside(&self, point: &'static str) -> Option<Self> {
        let in_force = self.persist.in_force();
        let mode = in_force.map_or(Some(self.mode), |in_force| {
            point_mode(true, &in_force.settings(), point)
        });
        (mode == Some(self.mode)).then(|| Self {
            ours: self.ours.beside(point),
            point,
            policy: None,
            ..self.clone()
        })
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

    pub fn applies(&self) -> bool {
        self.mode == DecisionMode::On
    }

    pub fn inline(mut self) -> Self {
        self.ours = self.ours.inline(INLINE_TIMEOUT);
        #[cfg(any(test, feature = "test-seams"))]
        if let Some(typed) = &mut self.typed {
            typed.within = INLINE_TIMEOUT;
        }
        self
    }

    #[must_use]
    pub fn soon(mut self) -> Self {
        self.ours = self.ours.soon();
        self
    }

    pub fn model(&self) -> &str {
        self.ours.model()
    }

    fn answer<'a>(&'a self, request: &'a DecisionRequest) -> Answering<'a> {
        #[cfg(any(test, feature = "test-seams"))]
        if let Some(typed) = &self.typed {
            return Box::pin(typed.answer(request));
        }
        Box::pin(self.ours.answer(request))
    }

    pub async fn wait_until_loaded(
        &self,
        variant: &str,
        call: (&Value, &BTreeMap<String, Question>),
        limit: std::time::Duration,
    ) -> bool {
        if self.asks_fits && learning::answers_all(self.point, variant, std::iter::once(call)) {
            return true;
        }
        if !SHARED.is_closed() {
            return false;
        }
        #[cfg(any(test, feature = "test-seams"))]
        if let Some(typed) = &self.typed {
            return typed.has_loaded(limit).await;
        }
        self.ours.has_loaded(limit).await
    }

    pub fn persist(&self) -> &PersistHandle {
        &self.persist
    }

    pub(super) fn within(&self) -> std::time::Duration {
        #[cfg(any(test, feature = "test-seams"))]
        if let Some(typed) = &self.typed {
            return typed.within;
        }
        self.ours.within()
    }

    pub fn answerer_revision(&self, variant: &str) -> String {
        let model = self.ours.revision();
        let fitted = learning::version(self.point, variant).filter(|_| self.asks_fits);
        match fitted {
            Some(fitted) => format!("{model}+{fitted}"),
            None => model,
        }
    }

    async fn hear(&self, request: &DecisionRequest, fitted: &Fitted) -> Answered {
        if fitted.answers_all(&request.questions) {
            return fitted.alone(request);
        }
        let sent = tokio::time::Instant::now();
        let answer = self.answer(request).await;
        fitted.after_fallback(answer, request.questions.len(), sent.elapsed())
    }

    pub async fn ask(
        &self,
        question_set: &'static str,
        mut state: Value,
        questions: BTreeMap<String, Question>,
        mut subject: DecisionSubject,
        thresholds: Value,
    ) -> Asked {
        let prepared = if self.asks_fits
            && matches!(self.mode, DecisionMode::On | DecisionMode::Shadow)
        {
            learning::dialogue::prepare(self, question_set, &mut state, &questions, &mut subject)
                .await
        } else {
            None
        };
        let mut call = match self.open(question_set, state, questions, subject, thresholds) {
            Ok(call) => call,
            Err(asked) => return asked,
        };
        if let Some(start) = prepared {
            call.draft.include_context(start.into_std());
            call.fitted.include_context(start);
        }
        let answer = self.hear(&call.request, &call.fitted);
        let outcome = recorded(
            &self.persist,
            &call.request,
            &call.context,
            answer,
            (&mut call.draft, &call.fitted),
        )
        .await;
        Asked {
            attempt_id: call.draft.finish(),
            ..self.settle(
                &call.fitted,
                call.expected,
                outcome.record_id,
                outcome.result,
            )
        }
    }

    pub async fn ask_unrecorded(
        &self,
        question_set: &'static str,
        state: Value,
        questions: BTreeMap<String, Question>,
        subject: DecisionSubject,
        thresholds: Value,
    ) -> (Asked, Option<Unrecorded>) {
        let mut call = match self.open(question_set, state, questions, subject, thresholds) {
            Ok(call) => call,
            Err(asked) => return (asked, None),
        };
        let (body, answered, result) = self.hear(&call.request, &call.fitted).await;
        call.draft.heard(call.expected, &result, &call.fitted);
        let asked = Asked {
            attempt_id: call.draft.attempt_id(),
            ..self.settle(&call.fitted, call.expected, None, result)
        };
        let pending = Unrecorded {
            persist: self.persist.clone(),
            context: call.context,
            request: call.request,
            body,
            call: answered,
            asked_at: call.asked_at,
            fail_open: asked.failed(),
            draft: call.draft,
        };
        (asked, Some(pending))
    }

    fn open(
        &self,
        question_set: &'static str,
        mut state: Value,
        questions: BTreeMap<String, Question>,
        subject: DecisionSubject,
        thresholds: Value,
    ) -> Result<Call, Asked> {
        let expected = questions.len();
        let asking = Asking {
            point: self.point,
            variant: question_set,
            state: &state,
            questions: &questions,
            subject: &subject,
            mode: self.mode,
            at: chrono::Utc::now(),
        };
        if let Some(skip) = self.screen(&subject) {
            trace::skipped(&self.persist, &asking, skip.as_str());
            return Err(Asked::skipped(skip, expected));
        }
        let mut draft = Draft::of(self, &asking, &thresholds);
        let asked_at = asking.at;
        let fitted = if self.asks_fits {
            Fitted::of(self.point, question_set, &state, &questions)
        } else {
            Fitted::default()
        };
        let without_a_model = fitted.answers_all(&questions);
        let gate = if without_a_model {
            Ok(None)
        } else {
            breaker_gate(std::time::Instant::now(), expected)
        };
        let trial = match gate {
            Ok(trial) => trial,
            Err(refused) => {
                return Err(Asked {
                    attempt_id: draft.refused_by_breaker(refused.error.as_deref(), &fitted),
                    answers: fitted.answers(),
                    ..refused
                });
            }
        };
        trace::take_features(&mut state);
        let model = if without_a_model {
            LEARNED
        } else {
            self.model()
        };
        draft.answered_by(model);
        let mut context = DecisionContext::new(self.point, self.mode, question_set);
        context.subject = subject;
        context.thresholds = thresholds;
        Ok(Call {
            context,
            request: DecisionRequest {
                model: model.to_owned(),
                state,
                questions,
            },
            expected,
            asked_at,
            draft,
            fitted,
            _trial: trial,
        })
    }

    fn settle(
        &self,
        fitted: &Fitted,
        expected: usize,
        record_id: Option<i64>,
        result: Result<DecisionResponse, LlmError>,
    ) -> Asked {
        match &result {
            Ok(response) if response.model == LEARNED => {}
            Ok(_) => SHARED.succeeded(),
            Err(LlmError::Timeout) if self.ours.is_waited_for() => {}
            Err(e) if breaks(e) => SHARED.failed(std::time::Instant::now()),
            Err(_) => {}
        }
        let failed = result.is_err();
        let mut asked = settled(expected, record_id, result);
        if failed {
            asked.answers = fitted.answers();
        }
        asked
    }

    pub async fn mark(&self, asked: &Asked, composed: Value, applied: &'static str) {
        self.mark_items(asked, composed, applied, &[]).await;
    }

    pub async fn mark_items(
        &self,
        asked: &Asked,
        composed: Value,
        applied: &'static str,
        effects: &[ItemEffect],
    ) {
        trace::came_to(self, asked.attempt_id, (&composed, applied), effects);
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

struct Call {
    context: DecisionContext,
    request: DecisionRequest,
    expected: usize,
    asked_at: chrono::DateTime<chrono::Utc>,
    draft: Draft,
    fitted: Fitted,
    _trial: Option<super::breaker::Trial<'static>>,
}

fn breaker_gate(
    now: std::time::Instant,
    expected: usize,
) -> Result<Option<super::breaker::Trial<'static>>, Asked> {
    match SHARED.gate(now) {
        super::breaker::Gate::Open { .. } => Err(Asked {
            expected,
            ..Asked::failed_with("decisions breaker open after repeated failures")
        }),
        super::breaker::Gate::Probe => Ok(Some(SHARED.trial())),
        super::breaker::Gate::Closed => Ok(None),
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

pub fn noul(instructions: &str, yes: &str, no: &str) -> Question {
    Question::Noul {
        instructions: instructions.to_owned(),
        criteria: super::NoulCriteria {
            yes: yes.to_owned(),
            no: no.to_owned(),
        },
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
