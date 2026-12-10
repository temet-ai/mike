use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Duration, Utc};

use super::Pass;

const FIRST_HOLD: Duration = Duration::hours(1);
const LONGEST_HOLD: Duration = Duration::hours(12);
const BAD_PASSES_TO_HOLD: u32 = 3;

#[derive(Debug, Default)]
struct State {
    until: Option<DateTime<Utc>>,
    bad_passes: u32,
    holds: u32,
}

#[derive(Debug, Default)]
pub struct MachineGate {
    state: Mutex<State>,
}

pub static GATE: MachineGate = MachineGate::new();

impl MachineGate {
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                until: None,
                bad_passes: 0,
                holds: 0,
            }),
        }
    }

    pub fn holding(&self, now: DateTime<Utc>) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .until
            .is_some_and(|until| now < until)
    }

    pub fn after_pass(&self, pass: &Pass, now: DateTime<Utc>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if pass.judged > 0 {
            *state = State::default();
            return;
        }
        if pass.credential_failed || (pass.failed > 0 && !pass.rate_limited) {
            state.bad_passes += 1;
        }
        if pass.credential_failed || state.bad_passes >= BAD_PASSES_TO_HOLD {
            let hold = FIRST_HOLD * 2_i32.pow(state.holds.min(4));
            state.until = Some(now + hold.min(LONGEST_HOLD));
            state.holds += 1;
            state.bad_passes = 0;
        }
    }
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
