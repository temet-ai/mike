use std::time::Duration;

use crate::session_state::SessionKind;

pub const PEOPLE: &[SessionKind] = &[
    SessionKind::Interactive,
    SessionKind::Stage,
    SessionKind::Unknown,
];

pub const PEOPLE_AND_SEATS: &[SessionKind] = &[
    SessionKind::Interactive,
    SessionKind::Stage,
    SessionKind::Unknown,
    SessionKind::FleetSeat,
    SessionKind::Template,
];

pub const PEOPLE_SEATS_AND_CODEX: &[SessionKind] = &[
    SessionKind::Interactive,
    SessionKind::Stage,
    SessionKind::Unknown,
    SessionKind::FleetSeat,
    SessionKind::Template,
    SessionKind::Codex,
];

pub const OPERATORS: &[SessionKind] = &[SessionKind::Interactive, SessionKind::Unknown];

pub const SEATS: &[SessionKind] = &[SessionKind::FleetSeat, SessionKind::Template];

pub const EVERY_KIND: &[SessionKind] = &SessionKind::ALL;

pub const DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub actor: &'static str,
    pub kinds: &'static [SessionKind],
    pub window: Option<Duration>,
    pub skip_ended: bool,
    pub counts: bool,
}

impl Policy {
    pub const fn new(actor: &'static str, kinds: &'static [SessionKind]) -> Self {
        Self {
            actor,
            kinds,
            window: None,
            skip_ended: false,
            counts: true,
        }
    }

    pub const fn within(mut self, window: Duration) -> Self {
        self.window = Some(window);
        self
    }

    pub const fn skipping_ended(mut self) -> Self {
        self.skip_ended = true;
        self
    }

    pub const fn uncounted(mut self) -> Self {
        self.counts = false;
        self
    }

    pub fn leaves_alone(&self, kind: Option<SessionKind>) -> bool {
        !self.kinds.contains(&kind.unwrap_or(SessionKind::Unknown))
    }
}
