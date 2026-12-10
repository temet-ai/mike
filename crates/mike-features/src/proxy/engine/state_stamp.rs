use uuid::Uuid;

use crate::state::AppState;
use crate::wire::manifest::StateStamp;
use mike_base::mike_state::boot::current_boot;
use mike_base::session_state::actors::calls::cached_by_uuid;
use mike_base::session_state::current;

pub fn current(state: &AppState, session: &str) -> StateStamp {
    let view = Uuid::parse_str(session).ok().and_then(cached_by_uuid);
    StateStamp {
        settings_version: state.in_force.version(),
        boot_generation: current_boot(),
        session_kind: view
            .as_ref()
            .and_then(|view| view.kind)
            .map(|kind| kind.as_str().to_owned()),
        kind_rule: view
            .as_ref()
            .and_then(|view| view.kind_rule)
            .map(|rule| rule.as_str().to_owned()),
        context_id: current::current(session).map(|row| row.id),
    }
}

#[cfg(test)]
#[path = "state_stamp_db_tests.rs"]
mod state_stamp_db_tests;
