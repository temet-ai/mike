use crate::launch::state::LaunchState;

use super::AppState;

impl AppState {
    pub fn launch_state(&self) -> LaunchState {
        LaunchState {
            base: self.base.clone(),
            poll_answers: self.poll_answers.clone(),
        }
    }
}
