use tokio::task::JoinHandle;
use uuid::Uuid;

use super::DeliveredLesson;
use super::new_messages::earlier_messages;
use super::origin::{LessonLine, lesson_lines};
use crate::lesson_cache::supply_hold::{self, History, supplies};
use crate::lesson_worker::LessonSnapshot;
use crate::observability::spans::spawn_tracked;
use crate::state::AppState;
use crate::state_store::{REQUEST_PRIME_BUDGET, WORKER_READ_BUDGET, prime_session, session_memos};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};
use mike_base::session_state::current;

pub fn look_up(state: &AppState, session: Uuid) -> Option<JoinHandle<()>> {
    let persist = state.persist()?.clone();
    if supply_hold::history_is_read(&session.to_string()) {
        return None;
    }
    Some(spawn_tracked(&state.tracker, async move {
        fill_the_hold(&persist, session).await;
    }))
}

pub async fn wait_for(lookup: Option<JoinHandle<()>>) {
    let Some(lookup) = lookup else {
        return;
    };
    if tokio::time::timeout(REQUEST_PRIME_BUDGET, lookup)
        .await
        .is_err()
    {
        tracing::info!(
            "lesson delivery: what a copied history holds is not read yet; this prompt's lessons do not wait for it"
        );
    }
}

async fn fill_the_hold(persist: &PersistHandle, session: Uuid) {
    let id = session.to_string();
    let read = tokio::time::timeout(WORKER_READ_BUDGET, held_by_parent(persist, session)).await;
    let problem = match read {
        Ok(Ok(Some(history))) if prime_session(&id, WORKER_READ_BUDGET).await.known() => {
            supply_hold::start_from(&id, history);
            return;
        }
        Ok(Ok(Some(_))) => "the session's own hold did not load".to_owned(),
        Ok(Ok(None)) => "the hold of the session it was copied from did not load".to_owned(),
        Ok(Err(error)) => error.to_string(),
        Err(_) => format!("ran past its {} ms budget", WORKER_READ_BUDGET.as_millis()),
    };
    tracing::warn!(session_id = %session, %problem, "lesson delivery: what this session's copied history holds was not read; the next prompt reads it again");
}

async fn held_by_parent(
    persist: &PersistHandle,
    session: Uuid,
) -> Result<Option<History>, PersistError> {
    let Some(copy) = persist.lessons().copied_from(session).await? else {
        return Ok(Some(History::default()));
    };
    let parent = copy.parent.to_string();
    let (_, context) = tokio::join!(
        prime_session(&parent, WORKER_READ_BUDGET),
        persist.current_context_of(copy.parent),
    );
    if let Some(context) = context? {
        current::remember(&parent, context);
    }
    Ok(supply_hold::history_of(&parent, copy.at))
}

pub fn note_first_request(state: &AppState, snapshot: &LessonSnapshot, session: &str, body: &[u8]) {
    if supply_hold::first_request_is_read(session) {
        return;
    }
    let lines = earlier_messages(body).map(|earlier| lesson_lines(&earlier));
    let lessons = in_force(snapshot, &lines.unwrap_or_default());
    if session_memos().is_known(session) {
        supply_hold::note_history(session, &lessons);
        return;
    }
    let session = session.to_owned();
    spawn_tracked(&state.tracker, async move {
        if prime_session(&session, WORKER_READ_BUDGET).await.known() {
            supply_hold::note_history(&session, &lessons);
        }
    });
}

fn in_force(snapshot: &LessonSnapshot, lines: &[LessonLine]) -> Vec<(i64, i32)> {
    if lines.is_empty() {
        return Vec::new();
    }
    snapshot
        .shared
        .iter()
        .chain(snapshot.by_project.values().flatten())
        .filter(|lesson| lines.iter().any(|line| line.holds(lesson)))
        .map(|lesson| (lesson.id, lesson.revision))
        .collect()
}

pub fn leave_out_held(session: &str, lessons: &mut Vec<DeliveredLesson>) -> usize {
    let supplies = supplies(session);
    let asked = lessons.len();
    lessons.retain(|lesson| !supplies.holds_lesson(lesson.id, lesson.rev));
    asked - lessons.len()
}
