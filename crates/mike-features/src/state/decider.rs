use super::AppState;
use crate::llm::decisions::point::Decider;

impl AppState {
    pub fn decider(&self, point: &'static str) -> Option<Decider> {
        let persist = self.persist.as_ref()?;
        let overlay = self.in_force.settings();
        Decider::for_point(persist, self.in_force.toggles().decisions, &overlay, point)
    }
}
