use super::GuardTurn;
use crate::session_state::actors::{self, DAY, PEOPLE, Policy};

pub const POLICY: Policy = Policy::new("turn_guard", PEOPLE).within(DAY);

pub async fn leaves_alone(turn: &GuardTurn<'_>) -> bool {
    !actors::calls::decide_current(turn.persist, &POLICY, turn.session_db_id)
        .await
        .acts()
}
