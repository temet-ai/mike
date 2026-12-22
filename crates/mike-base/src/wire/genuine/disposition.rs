use super::markers::{INTERRUPTED_BY_USER, MID_TURN_LEAD_IN};
use super::{DispositionClass, PromptClass};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnDisposition {
    OperatorTurn,
    LauncherTurn,
    MachineSegment,
    PromptInLoop,
    LauncherPromptInLoop,
    Attach,
    Ignore,
}

impl TurnDisposition {
    pub fn opens_from_loop(self) -> Option<TurnDisposition> {
        match self {
            TurnDisposition::PromptInLoop => Some(TurnDisposition::OperatorTurn),
            TurnDisposition::LauncherPromptInLoop => Some(TurnDisposition::LauncherTurn),
            _ => None,
        }
    }
}

pub struct LaneFacts<'a> {
    pub turn_origin: &'a str,
    pub is_user_prompt_type: bool,
    pub has_agent_id: bool,
}

fn is_primary_lane(turn_origin: &str) -> bool {
    turn_origin.eq_ignore_ascii_case("primary") || turn_origin.eq_ignore_ascii_case("primary_first")
}

pub fn turn_disposition(lane: &LaneFacts<'_>, class: &PromptClass) -> TurnDisposition {
    if !is_primary_lane(lane.turn_origin) || lane.has_agent_id {
        return TurnDisposition::Attach;
    }
    if !lane.is_user_prompt_type {
        return match class.kind.class() {
            DispositionClass::Operator => TurnDisposition::PromptInLoop,
            DispositionClass::Launcher => TurnDisposition::LauncherPromptInLoop,
            _ => TurnDisposition::Attach,
        };
    }
    match class.kind.class() {
        DispositionClass::Operator => TurnDisposition::OperatorTurn,
        DispositionClass::Launcher => TurnDisposition::LauncherTurn,
        DispositionClass::InLaneMachine => TurnDisposition::MachineSegment,
        DispositionClass::LaneForeign => TurnDisposition::Attach,
        DispositionClass::Probe => TurnDisposition::Ignore,
    }
}

pub fn carries_prompt_marker(human_prompt: &str) -> bool {
    let text = human_prompt.trim_start();
    text.starts_with(INTERRUPTED_BY_USER) || text.starts_with(MID_TURN_LEAD_IN)
}
