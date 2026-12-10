use crate::store::persistence::lessons_repo::LessonsPersist as _;

use crate::held_blocks::BlockKey;
use crate::state::AppState;

pub fn spawn_record_holdings(
    state: &AppState,
    session: &str,
    route: &'static str,
    fresh: Vec<(i64, i32)>,
    carrier: Option<&BlockKey>,
) {
    let Some(persist) = state.persist.clone() else {
        return;
    };
    if fresh.is_empty() {
        return;
    }
    let session = session.to_owned();
    let carrier = carrier.cloned();
    crate::observability::spans::spawn_tracked(&state.tracker, async move {
        if let Err(error) = persist
            .lessons()
            .record_lesson_holdings(&session, route, &fresh, carrier.as_ref())
            .await
        {
            tracing::warn!(session_id = %session, %error, "lesson holdings write failed");
        }
    });
}

pub fn spawn_record_call(state: &AppState, session: &str, lessons: i32, bytes: i64) {
    let Some(persist) = state.persist.clone() else {
        return;
    };
    let session = session.to_owned();
    crate::observability::spans::spawn_tracked(&state.tracker, async move {
        if let Err(error) = persist
            .lessons()
            .record_lesson_delivery(&session, lessons, bytes)
            .await
        {
            tracing::warn!(session_id = %session, %error, "lesson delivery write failed");
        }
    });
}

#[cfg(test)]
#[path = "holdings_state_memos_tests.rs"]
mod state_memos;
