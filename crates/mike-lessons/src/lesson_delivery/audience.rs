use chrono::Utc;
use uuid::Uuid;

use crate::lesson_cache::SessionAudience;
use crate::session_state::SessionKind;
use crate::session_state::actors::{self, Inputs, OPERATORS, Policy, SessionView};
use crate::session_state::kind::is_stage_cwd;
use crate::state_store::REQUEST_PRIME_BUDGET;
use crate::store::persistence::PersistHandle;

pub static POLICY: Policy = Policy::new("operator_lessons", OPERATORS).uncounted();

pub fn of_view(view: Option<&SessionView>, cwd: Option<&str>) -> SessionAudience {
    let Some(view) = view else {
        return SessionAudience::Unattended;
    };
    let mut view = view.clone();
    let undecided = matches!(view.kind, None | Some(SessionKind::Unknown));
    if undecided && cwd.is_some_and(is_stage_cwd) {
        view.kind = Some(SessionKind::Stage);
    }
    let decision = actors::decide(&view, &POLICY, Inputs::with_cap(i64::MAX), Utc::now());
    if decision.acts() {
        SessionAudience::Operator
    } else {
        SessionAudience::Unattended
    }
}

pub async fn of_session(
    persist: Option<&PersistHandle>,
    session: &str,
    cwd: Option<&str>,
) -> SessionAudience {
    let view = match persist {
        Some(persist) => tokio::time::timeout(REQUEST_PRIME_BUDGET, view_of(persist, session))
            .await
            .ok()
            .flatten(),
        None => None,
    };
    let audience = of_view(view.as_ref(), cwd);
    tracing::debug!(
        session_id = %session,
        kind = ?view.as_ref().and_then(|view| view.kind),
        audience = audience.code(),
        "lesson delivery: the session's audience"
    );
    audience
}

async fn view_of(persist: &PersistHandle, session: &str) -> Option<SessionView> {
    let uuid = Uuid::parse_str(session).ok()?;
    if let Some(view) = actors::calls::cached_by_uuid(uuid) {
        return Some(view);
    }
    let id = persist.session_row_id(uuid).await.ok().flatten()?;
    actors::views_for(persist, &[id]).await.remove(&id)
}

#[cfg(test)]
#[path = "audience_tests.rs"]
mod tests;
