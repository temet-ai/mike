use crate::session_state::KindRule;
use crate::session_state::actors::{self, PEOPLE, Policy};
use crate::store::persistence::PersistHandle;

pub const POLICY: Policy = Policy::new("text_origin", PEOPLE);

pub fn asks(persist: Option<&PersistHandle>, session_db_id: i64) -> bool {
    if actors::calls::cached(session_db_id)
        .is_some_and(|view| view.kind_ranked_above(KindRule::EntrypointCli.rank()))
    {
        return false;
    }
    actors::decide_cached(persist, &POLICY, session_db_id).acts()
}

#[cfg(test)]
#[path = "text_origin_gate_tests.rs"]
mod text_origin_gate_tests;
