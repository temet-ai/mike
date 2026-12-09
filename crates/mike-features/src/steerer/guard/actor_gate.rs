use super::GuardTurn;
use crate::session_state::actors::{self, DAY, PEOPLE, Policy};

pub const POLICY: Policy = Policy::new("turn_guard", PEOPLE).within(DAY);

pub fn leaves_alone(turn: &GuardTurn<'_>) -> bool {
    !actors::decide_cached(Some(turn.persist), &POLICY, turn.session_db_id).acts()
}
