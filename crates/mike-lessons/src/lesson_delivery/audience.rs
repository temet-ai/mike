use chrono::Utc;
use uuid::Uuid;

use crate::lesson_cache::SessionAudience;
use crate::session_state::SessionKind;
use crate::session_state::actors::{self, Inputs, OPERATORS, Policy, SessionView};
use crate::session_state::interjection::stage_key;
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
    let attended = decision.acts();
    match stage_key(view.launcher, &view.launched_for) {
        Some(key) => SessionAudience::Stage { key, attended },
        None if attended => SessionAudience::Operator,
        None => SessionAudience::Unattended,
    }
}

pub enum Seen {
    View(SessionView),
    NotYet,
    Unread,
}

pub fn of_seen(seen: &Seen, cwd: Option<&str>) -> SessionAudience {
    match seen {
        Seen::View(view) => of_view(Some(view), cwd),
        Seen::NotYet => of_view(Some(&SessionView::unknown(0)), cwd),
        Seen::Unread => SessionAudience::Unattended,
    }
}

pub async fn of_session(
    persist: Option<&PersistHandle>,
    session: &str,
    cwd: Option<&str>,
) -> SessionAudience {
    let seen = match persist {
        Some(persist) => tokio::time::timeout(REQUEST_PRIME_BUDGET, seen(persist, session))
            .await
            .unwrap_or(Seen::Unread),
        None => Seen::Unread,
    };
    let audience = of_seen(&seen, cwd);
    tracing::debug!(
        session_id = %session,
        kind = ?match &seen {
            Seen::View(view) => view.kind,
            Seen::NotYet | Seen::Unread => None,
        },
        audience = audience.code(),
        "lesson delivery: the session's audience"
    );
    audience
}

async fn seen(persist: &PersistHandle, session: &str) -> Seen {
    let Ok(uuid) = Uuid::parse_str(session) else {
        return Seen::Unread;
    };
    if let Some(view) = actors::calls::cached_by_uuid(uuid) {
        return Seen::View(view);
    }
    match persist.session_row_id(uuid).await {
        Ok(Some(id)) => actors::views_for(persist, &[id])
            .await
            .remove(&id)
            .map_or(Seen::Unread, Seen::View),
        Ok(None) => Seen::NotYet,
        Err(_) => Seen::Unread,
    }
}

#[cfg(test)]
#[path = "audience_tests.rs"]
mod tests;
