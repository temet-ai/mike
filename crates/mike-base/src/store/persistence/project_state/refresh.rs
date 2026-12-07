use std::future::Future;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::change_feed::ChangeFeed;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;

pub const PROJECT_LOCATIONS: &str = "project_locations";
pub const RECALL_TOPICS: &str = "recall_topics";
pub const FILTER_RULES: &str = "filter_rules";

const WAKE_AT_LEAST_EVERY: Duration = Duration::from_secs(600);

pub async fn follow_generation<F, Fut>(
    feed: ChangeFeed,
    name: &'static str,
    shutdown: CancellationToken,
    mut reload: F,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
{
    let watched = [RowChangedTable::ChangeGenerations];
    let dirty = feed.subscribe_sessions(&watched);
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
        tracing::warn!(%error, "project state: could not reload the location index");
        return;
    }
    match persist.resume_pending_replacements().await {
        Ok(0) => {}
        Ok(done) => tracing::info!(done, "project state: re-placed sessions under new locations"),
        Err(error) => tracing::warn!(%error, "project state: re-placement under new locations failed"),
    }
}

pub fn spawn_location_refresher(
    tracker: &tokio_util::task::TaskTracker,
    persist: PersistHandle,
    feed: ChangeFeed,
    shutdown: CancellationToken,
) {
    tracker.spawn(async move {
        follow_generation(feed, PROJECT_LOCATIONS, shutdown, || {
            let persist = persist.clone();
            async move { refresh_locations(&persist).await }
        })
        .await;
    });
}
