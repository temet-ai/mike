use std::future::Future;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::SessionPlaceMap;
use crate::change_feed::{ChangeFeed, DirtySessions, Drained};
use crate::store::models::RowChangedTable;
use crate::store::persistence::{PersistError, PersistHandle};

mod follower;
use follower::{Follower, Progress};

pub const PROJECT_LOCATIONS: &str = "project_locations";
pub const RECALL_TOPICS: &str = "recall_topics";
pub const FILTER_RULES: &str = "filter_rules";

pub const SESSION_PROJECTS: &str = "session_projects";

#[derive(Clone, Copy)]
pub struct Checkpoint {
    name: &'static str,
    processed: Option<i64>,
}

impl Checkpoint {
    pub fn pending(name: &'static str) -> Self {
        Self {
            name,
            processed: None,
        }
    }
}

pub async fn initial_load<F, Fut>(
    persist: &PersistHandle,
    name: &'static str,
    reload: F,
) -> Result<Checkpoint, PersistError>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<(), PersistError>>,
{
    let observed = read_generation(persist, name).await;
    reload().await?;
    Ok(Checkpoint {
        name,
        processed: Some(observed?),
    })
}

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
    persist: PersistHandle,
    feed: ChangeFeed,
    dirty: DirtySessions,
    checkpoint: Checkpoint,
    shutdown: CancellationToken,
    reload: F,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<(), PersistError>>,
{
    Follower {
        feed,
        dirty,
        name: checkpoint.name,
        processed: checkpoint.processed,
        shutdown,
    }
    .run(|| read_generation(&persist, checkpoint.name), reload)
    .await;
}

async fn read_generation(persist: &PersistHandle, name: &str) -> Result<i64, PersistError> {
    crate::metrics::time_db("projection_generation", async {
        sqlx::query_scalar!(
            "SELECT generation FROM memory.change_generations WHERE name = $1",
            name
        )
        .fetch_optional(persist.pool())
        .await?
        .ok_or_else(|| {
            PersistError::DataInvariant(format!("missing projection generation: {name}"))
        })
    })
    .await
}

pub async fn refresh_locations(persist: &PersistHandle) -> Result<(), PersistError> {
    persist.reload_location_index().await?;
    let done = persist.resume_pending_replacements().await?;
    log_resumed(done);
    Ok(())
}

fn log_resumed(done: usize) {
    if done > 0 {
        tracing::info!(
            done,
            "project state: re-placed sessions under new locations"
        );
    }
}

pub async fn load_session_projects(
    persist: &PersistHandle,
    map: &SessionPlaceMap,
) -> Result<(), PersistError> {
    map.replace_all(persist.placed_session_projects().await?);
    Ok(())
}

async fn sync_dirty_sessions(
    persist: &PersistHandle,
    map: &SessionPlaceMap,
    drained: &Drained,
) -> Result<(), PersistError> {
    if drained.everything {
        return load_session_projects(persist, map).await;
    }
    let sessions: Vec<Uuid> = drained
        .sessions
        .iter()
        .filter_map(|session| Uuid::parse_str(session).ok())
        .collect();
    if sessions.is_empty() {
        return Ok(());
    }
    let rows = persist.session_projects_of(&sessions).await?;
    let found: std::collections::HashSet<_> = rows.iter().map(|(session, _)| *session).collect();
    for session in sessions.iter().filter(|session| !found.contains(session)) {
        map.forget(&session.to_string());
    }
    map.apply(rows);
    Ok(())
}

async fn refresh_sessions(
    persist: &PersistHandle,
    map: &SessionPlaceMap,
    drained: &Drained,
    progress: &mut Progress,
) -> Result<(), PersistError> {
    if drained.everything || Instant::now() >= progress.reconcile_at {
        let observed = read_generation(persist, SESSION_PROJECTS).await?;
        progress.source(observed);
        if drained.everything || progress.processed != Some(observed) {
            progress.pending();
            load_session_projects(persist, map).await?;
        } else {
            sync_dirty_sessions(persist, map, drained).await?;
        }
        progress.succeeded(Some(observed));
    } else {
        sync_dirty_sessions(persist, map, drained).await?;
        progress.succeeded(None);
    }
    Ok(())
}

pub fn spawn_session_project_sync(
    persist: PersistHandle,
    feed: ChangeFeed,
    dirty: DirtySessions,
    shutdown: CancellationToken,
    map: SessionPlaceMap,
    checkpoint: Checkpoint,
) {
    tokio::spawn(async move {
        let watched = [
            RowChangedTable::Sessions,
            RowChangedTable::ChangeGenerations,
        ];
        let mut progress = Progress::new(SESSION_PROJECTS);
        progress.processed = checkpoint.processed;
        while !shutdown.is_cancelled() {
            let since = feed.generation();
            if progress.ready() {
                let drained = dirty.drain();
                if (drained.everything
                    || !drained.sessions.is_empty()
                    || Instant::now() >= progress.reconcile_at)
                    && let Err(error) =
                        refresh_sessions(&persist, &map, &drained, &mut progress).await
                {
                    dirty.retry(drained);
                    progress.failed(&error);
                }
            }
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                _ = feed.wait_for_change(&watched, since, progress.wait()) => {}
            }
        }
    });
}

pub fn spawn_location_refresher(
    persist: PersistHandle,
    feed: ChangeFeed,
    dirty: DirtySessions,
    shutdown: CancellationToken,
    checkpoint: Checkpoint,
) {
    tokio::spawn(async move {
        follow_generation(persist.clone(), feed, dirty, checkpoint, shutdown, || {
            let persist = persist.clone();
            async move { refresh_locations(&persist).await }
        })
        .await;
    });
}

#[cfg(test)]
#[path = "refresh/session_tests.rs"]
mod session_tests;
