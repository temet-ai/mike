use std::sync::Arc;

use super::point::{Asked, Decider, point_mode};
use super::remembered::Answerer;
use crate::base_state::BaseState;
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;

#[derive(Clone)]
pub struct DecisionEnv {
    persist: PersistHandle,
    toggle_on: bool,
    overlay: Arc<SettingsOverlay>,
}

impl DecisionEnv {
    pub fn new(persist: PersistHandle, toggle_on: bool, overlay: Arc<SettingsOverlay>) -> Self {
        Self {
            persist,
            toggle_on,
            overlay,
        }
    }

    pub fn decider(&self, point: &'static str) -> Option<Decider> {
        Decider::for_point(&self.persist, self.toggle_on, &self.overlay, point)
    }

    pub fn answerer(&self, point: &'static str, question_set: &str) -> Option<Answerer> {
        let mode = point_mode(self.toggle_on, &self.overlay, point)?;
        let decider = Decider::with_mode(&self.persist, &self.overlay, point, mode);
        Some(decider.answerer(question_set))
    }

    pub fn persist(&self) -> &PersistHandle {
        &self.persist
    }
}

impl BaseState {
    pub fn decision_env(&self) -> Option<DecisionEnv> {
        if !self.in_force.toggles().decisions {
            return None;
        }
        let persist = self.persist.clone()?;
        Some(DecisionEnv::new(persist, true, self.in_force.settings()))
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Pace {
    left: usize,
    stopped: bool,
}

impl Pace {
    pub fn new(max_calls: usize) -> Self {
        Self {
            left: max_calls,
            stopped: false,
        }
    }

    pub fn may_ask(&self) -> bool {
        !self.stopped && self.left > 0
    }

    pub fn spent(&mut self, asked: &Asked) {
        self.left = self.left.saturating_sub(1);
        if asked.failed() {
            self.stopped = true;
        }
    }
}

pub fn tail_chars(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        return text.trim().to_owned();
    }
    text.chars().skip(total - max).collect::<String>()
}

pub fn head_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pace_stops_after_the_budget_is_spent() {
        let mut pace = Pace::new(2);
        let ok = Asked::answered(std::collections::BTreeMap::new());
        pace.spent(&ok);
        assert!(pace.may_ask());
        pace.spent(&ok);
        assert!(!pace.may_ask());
        assert!(!pace.stopped);
    }

    #[test]
    fn pace_stops_early_on_a_failed_answer() {
        let mut pace = Pace::new(5);
        pace.spent(&Asked::failed_with(
            "the local model did not answer in time",
        ));
        assert!(!pace.may_ask());
        assert!(pace.stopped);
    }

    #[test]
    fn tail_chars_keeps_the_end_of_long_text() {
        assert_eq!(tail_chars("abcdef", 3), "def");
        assert_eq!(tail_chars(" abc ", 10), "abc");
    }
}
