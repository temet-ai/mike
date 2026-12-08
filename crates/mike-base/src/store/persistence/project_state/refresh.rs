use std::future::Future;
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::SessionProjectMap;
use crate::change_feed::{ChangeFeed, DirtySessions};
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;

pub const PROJECT_LOCATIONS: &str = "project_locations";
pub const RECALL_TOPICS: &str = "recall_topics";
pub const FILTER_RULES: &str = "filter_rules";

const WAKE_AT_LEAST_EVERY: Duration = Duration::from_secs(600);

fn quiet_subscription(feed: &ChangeFeed, tables: &[RowChangedTable]) -> DirtySessions {
    let dirty = feed.subscribe_sessions(tables);
    dirty.drain();
    dirty
}

pub fn generation_subscription(feed: &ChangeFeed) -> DirtySessions {
    quiet_subscription(feed, &[RowChangedTable::ChangeGenerations])
}

pub fn session_subscription(feed: &ChangeFeed) -> DirtySessions {
    quiet_subscription(feed, &[RowChangedTable::Sessions])
}

pub async fn follow_generation<F, Fut>(
    feed: ChangeFeed,
    dirty: DirtySessions,
    name: &'static str,
    shutdown: CancellationToken,
    mut reload: F,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
{
    let watched = [RowChangedTable::ChangeGenerations];
    loop {
        let since = feed.generation();
        let drained = dirty.drain();
        if drained.everything || drained.sessions.iter().any(|changed| changed == name) {
            reload().await;
        }
        tokio::select! {
            biased;
            () = shutdown.cancelled() => break,
            _ = feed.wait_for_change(&watched, since, WAKE_AT_LEAST_EVERY) => {}
        }
    }
}

pub async fn refresh_locations(persist: &PersistHandle) {
    if let Err(error) = persist.reload_location_index().await {
        log_index_failure(&error);
        return;
    }
    match persist.resume_pending_replacements().await {
        Ok(done) => log_resumed(done),
        Err(error) => log_resume_failure(&error),
    }
}

fn log_index_failure(error: &crate::store::persistence::PersistError) {
    tracing::warn!(%error, "project state: could not reload the location index");
}

fn log_resumed(done: usize) {
    if done > 0 {
        tracing::info!(
            done,
            "project state: re-placed sessions under new locations"
        );
    }
}

fn log_resume_failure(error: &crate::store::persistence::PersistError) {
    tracing::warn!(%error, "project state: re-placement under new locations failed");
}

pub async fn load_session_projects(persist: &PersistHandle, map: &SessionProjectMap) {
    match persist.placed_session_projects().await {
        Ok(rows) => map.replace_all(rows),
        Err(error) => tracing::warn!(%error, "project state: could not load the session projects"),
    }
}

async fn sync_dirty_sessions(
    persist: &PersistHandle,
    map: &SessionProjectMap,
    dirty: &DirtySessions,
) {
    let drained = dirty.drain();
    if drained.everything {
        load_session_projects(persist, map).await;
        return;
    }
    let sessions: Vec<Uuid> = drained
        .sessions
        .iter()
        .filter_map(|session| Uuid::parse_str(session).ok())
        .collect();
    if sessions.is_empty() {
        return;
    }
    match persist.session_projects_of(&sessions).await {
        Ok(rows) => map.apply(rows),
        Err(error) => tracing::warn!(%error, "project state: could not refresh session projects"),
    }
}

pub fn spawn_session_project_sync(
    tracker: &tokio_util::task::TaskTracker,
    persist: PersistHandle,
    feed: ChangeFeed,
    dirty: DirtySessions,
    shutdown: CancellationToken,
    map: SessionProjectMap,
) {
    tracker.spawn(async move {
        let watched = [RowChangedTable::Sessions];
        loop {
            let since = feed.generation();
            sync_dirty_sessions(&persist, &map, &dirty).await;
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                _ = feed.wait_for_change(&watched, since, WAKE_AT_LEAST_EVERY) => {}
            }
        }
    });
}

pub fn spawn_location_refresher(
    tracker: &tokio_util::task::TaskTracker,
    persist: PersistHandle,
    feed: ChangeFeed,
    dirty: DirtySessions,
    shutdown: CancellationToken,
) {
    tracker.spawn(async move {
        follow_generation(feed, dirty, PROJECT_LOCATIONS, shutdown, || {
            let persist = persist.clone();
            async move { refresh_locations(&persist).await }
        })
        .await;
    });
}
