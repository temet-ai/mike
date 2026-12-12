use std::time::Instant;

use super::{CallLimiter, Reservation};
use crate::llm::{LlmError, LlmRole};

impl CallLimiter {
    pub(crate) fn admit_spend(&self, role: LlmRole) -> Result<(), LlmError> {
        self.spend_refusal_for(role, &self.limits())
            .map_or(Ok(()), |refusal| Err(self.refuse_spend(role, refusal)))
    }

    pub(crate) fn note_admitted(&self, role: LlmRole, reservation: Option<&Reservation>) {
        let mut state = self.lock_state();
        state.prepare(&self.limits(), Instant::now());
        if !reservation.is_some_and(|held| held.consume(role, state.epochs())) {
            state.charge(role, 1);
        }
    }
}
