use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::change_feed::ChangeFeed;
use crate::mike_state::InForce;
use crate::state::AppState;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::worker_state::{Cadence, Ran, Skip, WorkerSpec};

use super::LessonCache;
use super::refresh::refresh_lesson_cache_inner;

const PASS_EVERY: Duration = Duration::from_secs(30);
const WATCHED: &[RowChangedTable] = &[RowChangedTable::Lessons];

pub const WORKER: WorkerSpec = WorkerSpec::new(
    "lesson_cache",
    Cadence::Event {
        backstop: Some(PASS_EVERY),
    },
);

pub fn spawn_lesson_cache(state: &AppState) {
    let Some(persist) = state.persist.clone() else {
        tracing::debug!("lesson_cache: no persistence; not spawning");
        return;
    };
    state.tracker.spawn(run(
        persist,
        state.lesson_cache.clone(),
        state.change_feed.clone(),
        state.in_force.clone(),
        state.shutdown(),
    ));
}

pub async fn run(
    persist: PersistHandle,
    cache: LessonCache,
    feed: ChangeFeed,
    toggles: InForce,
    shutdown: CancellationToken,
) {
    let record = crate::worker_state::record(Some(&persist), WORKER).await;
    let mut generation = feed.generation();
    refresh_lesson_cache_inner(&persist, &cache).await;
    crate::model_need::refresh(&persist, &cache).await;
    loop {
        generation = tokio::select! {
            biased;
            () = shutdown.cancelled() => return,
            changed = feed.wait_for_change(WATCHED, generation, PASS_EVERY) => changed,
        };
        if !toggles.toggles().lesson_worker {
            record.skipped(Skip::ToggleOff);
            continue;
        }
        record.started();
        let changed = refresh_lesson_cache_inner(&persist, &cache).await;
        crate::model_need::refresh(&persist, &cache).await;
        record.ran(Ran::event(!changed)).await;
    }
}
