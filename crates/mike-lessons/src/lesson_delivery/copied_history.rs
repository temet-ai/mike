use uuid::Uuid;

use super::DeliveredLesson;
use super::origin::mod_lesson_ids;
use crate::lesson_cache::supply_hold::{self, History, supplies};
use crate::lesson_worker::LessonSnapshot;
use crate::state::AppState;
use crate::state_store::{REQUEST_PRIME_BUDGET, WORKER_READ_BUDGET, prime_session, session_memos};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};
use mike_base::session_state::current;

pub async fn read(persist: Option<&PersistHandle>, session: Uuid) -> Option<History> {
    let Some(persist) = persist else {
        return Some(History::default());
    };
    if supply_hold::history_is_read(&session.to_string()) {
        return Some(History::default());
    }
    let read = tokio::time::timeout(REQUEST_PRIME_BUDGET, held_by_parent(persist, session)).await;
    let problem = match read {
        Ok(Ok(Some(history))) => return Some(history),
        Ok(Ok(None)) => "the hold of the session it was copied from did not load".to_owned(),
        Ok(Err(error)) => error.to_string(),
        Err(_) => format!(
            "ran past its {} ms budget",
            REQUEST_PRIME_BUDGET.as_millis()
        ),
    };
    tracing::warn!(session_id = %session, %problem, "lesson delivery: not known what this session's copied history holds; lessons wait for the next prompt");
    None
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
        prime_session(&parent, REQUEST_PRIME_BUDGET),
        persist.current_context_of(copy.parent),
    );
    if let Some(context) = context? {
        current::remember(&parent, context);
    }
    Ok(supply_hold::history_of(&parent, copy.at))
}

pub fn begin(session: &str, history: Option<History>) -> bool {
    let known = history.is_some();
    if let Some(history) = history {
        supply_hold::start_from(session, history);
    }
    known
}

pub fn note_lines(state: &AppState, snapshot: &LessonSnapshot, session: &str, body: &[u8]) {
    let without_a_line = supplies(session).without_a_line(&mod_lesson_ids(body));
    let lessons = in_force(snapshot, &without_a_line);
    if lessons.is_empty() {
        return;
    }
    if session_memos().is_known(session) {
        supply_hold::note_history(session, &lessons);
        return;
    }
    let session = session.to_owned();
    crate::observability::spans::spawn_tracked(&state.tracker, async move {
        if prime_session(&session, WORKER_READ_BUDGET).await.known() {
            supply_hold::note_history(&session, &lessons);
        }
    });
}

fn in_force(snapshot: &LessonSnapshot, ids: &[i64]) -> Vec<(i64, i32)> {
    if ids.is_empty() {
        return Vec::new();
    }
    let mut lessons: Vec<(i64, i32)> = snapshot
        .shared
        .iter()
        .chain(snapshot.by_project.values().flatten())
        .filter(|lesson| ids.contains(&lesson.id))
        .map(|lesson| (lesson.id, lesson.revision))
        .collect();
    lessons.sort_unstable();
    lessons.dedup_by_key(|(id, _)| *id);
    lessons
}

pub fn leave_out_held(session: &str, lessons: &mut Vec<DeliveredLesson>) -> usize {
    let supplies = supplies(session);
    let asked = lessons.len();
    lessons.retain(|lesson| !supplies.holds_lesson(lesson.id, lesson.rev));
    asked - lessons.len()
}
