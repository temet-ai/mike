use crate::api::poll_answers::PollAnswers;
use crate::base_state::BaseState;

#[derive(Clone)]
pub struct LaunchState {
    pub base: BaseState,
    pub poll_answers: PollAnswers,
}

impl std::ops::Deref for LaunchState {
    type Target = BaseState;

    fn deref(&self) -> &BaseState {
        &self.base
    }
}
