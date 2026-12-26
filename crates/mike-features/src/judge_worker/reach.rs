use super::session_end::rejudge;
use super::turn_sweep;
use crate::session_state::actors::Policy;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reach {
    #[default]
    Live,
    History,
    CatchUp,
}

impl Reach {
    pub fn is_live(self) -> bool {
        self == Self::Live
    }

    pub fn policy(self) -> &'static Policy {
        match self {
            Self::Live => &turn_sweep::POLICY,
            Self::History | Self::CatchUp => &rejudge::POLICY,
        }
    }

    pub fn may_ask_another_model(self) -> bool {
        self != Self::CatchUp
    }
}
