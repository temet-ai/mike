use crate::llm::text_origin::POLICY;
use crate::session_state::KindRule;
use crate::session_state::actors::{self, Decision, Skip};
use crate::store::persistence::PersistHandle;
use crate::wire::genuine::{PromptAuthor, PromptClass};

pub fn undecided(class: PromptClass) -> bool {
    class.author == PromptAuthor::Person && class.rule.is_none()
}

pub fn asks(persist: Option<&PersistHandle>, session_db_id: i64) -> bool {
    if actors::calls::cached(session_db_id)
        .is_some_and(|view| view.kind_ranked_above(KindRule::EntrypointCli.rank()))
    {
        return false;
    }
    matches!(
        actors::decide_cached(persist, &POLICY, session_db_id),
        Decision::Act | Decision::Skip(Skip::StateUnavailable)
    )
}

#[cfg(test)]
#[path = "text_origin_gate_tests.rs"]
mod text_origin_gate_tests;
