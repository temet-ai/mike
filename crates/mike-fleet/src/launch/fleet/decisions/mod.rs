pub mod commit_message;
pub mod config;
pub mod effort;
pub mod effort_queue;
pub mod failure_text;
pub mod seat_records;
pub mod stop;
pub mod stop_commands;
pub mod stop_facts;
pub mod stop_trace;
#[cfg(test)]
pub mod test_support;
pub mod text;
pub mod triage;
pub mod triage_history;
pub mod triage_rules;
pub mod wake;
pub mod wake_rules;

pub use config::{DecisionsDefinition, DecisionsOverride, Mode, Point};

use crate::base_state::BaseState;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::trace::passed_over;
use crate::mike_state::InForce;
use crate::store::persistence::PersistHandle;

#[derive(Clone)]
pub struct FleetDecisions {
    persist: PersistHandle,
    in_force: InForce,
}

impl FleetDecisions {
    pub fn new(persist: PersistHandle, in_force: InForce) -> Self {
        Self { persist, in_force }
    }

    pub fn from_state(state: &BaseState) -> Option<Self> {
        let persist = state.persist()?.clone();
        Some(Self::new(persist, state.in_force.clone()))
    }

    pub fn layer_on(&self) -> bool {
        self.in_force.toggles().decisions
    }

    pub fn persist(&self) -> &PersistHandle {
        &self.persist
    }

    pub fn decider(&self, point: Point, mode: Mode) -> Option<Decider> {
        let decision_mode = mode.decision_mode().filter(|_| self.layer_on());
        let Some(decision_mode) = decision_mode else {
            let reason = if self.layer_on() {
                "point_off"
            } else {
                "layer_off"
            };
            passed_over(&self.persist, point.name(), reason, 1);
            return None;
        };
        Some(Decider::with_mode(
            &self.persist,
            &self.in_force.settings(),
            point.name(),
            decision_mode,
        ))
    }
}
