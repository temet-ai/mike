use std::time::{Duration, Instant};

use serde_json::Value;
use uuid::Uuid;

use super::application::{self, EffectRow, ItemEffect};
use super::entry::{
    AnswerRow, Asking, Attempt, Decided, Entry, Opportunity, Origin, answer_rows, is_captured,
    role_of,
};
use super::writer;
use crate::llm::LlmError;
use crate::llm::decisions::fitted::Fitted;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::{DecisionOutcome, DecisionResponse};
use crate::store::persistence::PersistHandle;

const CANCELLED: &str = "cancelled";

pub struct Draft {
    persist: PersistHandle,
    point: &'static str,
    entry: Option<Box<Entry>>,
    effects: Vec<EffectRow>,
    asked: Instant,
}

impl Draft {
    pub fn of(decider: &Decider, asking: &Asking<'_>, thresholds: &Value) -> Self {
        let persist = decider.persist().clone();
        let machine = persist.host_machine();
        let attempt = Attempt {
            id: Uuid::new_v4(),
            role: role_of(decider.mode),
            origin: Origin::Fresh,
            outcome: CANCELLED,
            error: None,
            answerer: decider.model().to_owned(),
            answerer_revision: decider.answerer_revision(asking.variant),
            record_id: None,
            reused_record_id: None,
            thresholds: thresholds.clone(),
            asked_at: asking.at,
            took_ms: None,
            deadline_ms: u64::try_from(decider.within().as_millis()).ok(),
            timing: None,
            answers: Vec::new(),
        };
        let entry = Entry {
            opportunity: Opportunity::of(asking, machine).with_the_numbers_a_fit_reads(asking),
            attempt: Some(attempt),
        };
        Self {
            persist,
            point: decider.point,
            entry: is_captured(decider.mode).then(|| Box::new(entry)),
            effects: Vec::new(),
            asked: Instant::now(),
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Attempt)) {
        if let Some(attempt) = self.entry.as_mut().and_then(|entry| entry.attempt.as_mut()) {
            change(attempt);
        }
    }

    pub(crate) fn include_context(&mut self, start: Instant) {
        let Ok(duration) = chrono::Duration::from_std(self.asked.saturating_duration_since(start))
        else {
            return;
        };
        self.asked = start;
        self.change(|attempt| attempt.asked_at -= duration);
        if let Some(entry) = self.entry.as_mut() {
            let opportunity = &mut entry.opportunity;
            opportunity.first_asked_at -= duration;
            opportunity.known_until = opportunity.known_until.min(opportunity.first_asked_at);
        }
    }

    pub fn answerer(&self) -> Option<&str> {
        let attempt = self.entry.as_ref()?.attempt.as_ref()?;
        Some(&attempt.answerer_revision)
    }

    pub fn attempt_id(&self) -> Option<Uuid> {
        Some(self.entry.as_ref()?.attempt.as_ref()?.id)
    }

    fn answered(&mut self, expected: usize, answers: Vec<AnswerRow>, error: Option<&LlmError>) {
        let took = self.asked.elapsed();
        self.change(|attempt| {
            attempt.outcome = outcome(expected, &answers, error);
            attempt.error = error.map(ToString::to_string);
            attempt.took_ms = millis(took);
            attempt.answers = answers;
        });
    }

    pub fn refused_by_breaker(mut self, error: Option<&str>, fitted: &Fitted) -> Option<Uuid> {
        self.change(|attempt| {
            attempt.answers = fitted.rows();
            attempt.outcome = "breaker_open";
            attempt.error = error.map(ToOwned::to_owned);
            attempt.took_ms = Some(0);
        });
        self.finish()
    }

    pub fn reused(
        mut self,
        record_id: i64,
        decision: &Decided,
        rows: Vec<AnswerRow>,
    ) -> Option<Uuid> {
        if let Some(entry) = &mut self.entry {
            entry.opportunity.joins(decision);
        }
        self.answered(rows.len(), rows, None);
        self.change(|attempt| {
            attempt.origin = Origin::Reused;
            attempt.reused_record_id = Some(record_id);
        });
        self.facts_are_recorded();
        self.finish()
    }

    pub fn recorded(&mut self, record_id: Option<i64>) {
        self.change(|attempt| attempt.record_id = record_id);
        if record_id.is_some() {
            self.facts_are_recorded();
        }
    }

    fn facts_are_recorded(&mut self) {
        if let Some(entry) = &mut self.entry {
            entry.opportunity.facts_are_kept_elsewhere();
        }
    }

    pub fn answered_by(&mut self, model: &str) {
        self.change(|attempt| model.clone_into(&mut attempt.answerer));
    }

    pub fn heard(
        &mut self,
        expected: usize,
        result: &Result<DecisionResponse, LlmError>,
        fitted: &Fitted,
    ) {
        let mut rows = fitted.rows();
        if let Ok(response) = result {
            rows.extend(
                answer_rows("local_model", &response.answers)
                    .into_iter()
                    .filter(|row| !fitted.decides(&row.question_key)),
            );
        }
        self.answered(expected, rows, result.as_ref().err());
    }

    pub fn kept(&mut self, expected: usize, outcome: &DecisionOutcome, fitted: &Fitted) {
        self.heard(expected, &outcome.result, fitted);
        self.change(|attempt| {
            attempt.origin = Origin::Kept;
            attempt.reused_record_id = outcome.record_id;
        });
        if outcome.record_id.is_some() {
            self.facts_are_recorded();
        }
    }

    pub fn came_to(&mut self, done: (&Value, &str), effects: &[ItemEffect]) {
        if let Some(attempt_id) = self.attempt_id() {
            self.effects = application::rows(attempt_id, self.point, done, effects);
        }
    }

    pub fn finish(mut self) -> Option<Uuid> {
        let id = self.attempt_id();
        self.send();
        id
    }

    fn send(&mut self) {
        if let Some(entry) = self.entry.take() {
            writer::put(&self.persist, writer::Work::Attempt(entry));
            application::apply(&self.persist, self.point, std::mem::take(&mut self.effects));
        }
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        let took = self.asked.elapsed();
        self.change(|attempt| {
            if attempt.outcome == CANCELLED {
                attempt.took_ms = millis(took);
            }
        });
        self.send();
    }
}

fn millis(time: Duration) -> Option<u64> {
    u64::try_from(time.as_millis()).ok()
}

fn outcome(expected: usize, answers: &[AnswerRow], error: Option<&LlmError>) -> &'static str {
    let answered = answers
        .iter()
        .filter(|row| row.decides && row.answer.is_some())
        .count();
    match error {
        _ if answered > 0 && answered < expected => "partly_answered",
        None if answered == expected => "answered",
        None => "refused",
        Some(LlmError::Timeout) => "timeout",
        Some(LlmError::Http { .. }) => "http_error",
        Some(LlmError::Schema(_)) => "schema_error",
        Some(LlmError::Transport(_)) => "transport_error",
        Some(_) => "refused",
    }
}
