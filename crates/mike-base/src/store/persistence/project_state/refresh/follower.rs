use std::future::Future;
use std::time::Duration;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::change_feed::{ChangeFeed, DirtySessions};
use crate::store::models::RowChangedTable;

use super::super::super::PersistError;

pub(in super::super) const RECONCILE_EVERY: Duration = Duration::from_secs(600);

pub(super) struct Progress {
    pub(super) processed: Option<i64>,
    pub(super) reconcile_at: Instant,
    retry_at: Option<Instant>,
    failures: u32,
    pending_since: Option<Instant>,
    name: &'static str,
}

impl Progress {
    pub(super) fn new(name: &'static str) -> Self {
        Self {
            processed: None,
            reconcile_at: Instant::now(),
            retry_at: None,
            failures: 0,
            pending_since: None,
            name,
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.retry_at.is_none_or(|at| Instant::now() >= at)
    }

    pub(super) fn wait(&self) -> Duration {
        self.retry_at
            .unwrap_or(self.reconcile_at)
            .saturating_duration_since(Instant::now())
    }

    pub(super) fn pending(&mut self) {
        let since = *self.pending_since.get_or_insert_with(Instant::now);
        metrics::gauge!("mike_projection_refresh_pending_seconds", "projection" => self.name)
            .set(since.elapsed().as_secs_f64());
    }

    pub(super) fn source(&self, generation: i64) {
        metrics::gauge!("mike_projection_refresh_source_generation", "projection" => self.name)
            .set(generation as f64);
    }

    pub(super) fn succeeded(&mut self, generation: Option<i64>) {
        if let Some(generation) = generation {
            self.processed = Some(generation);
            self.reconcile_at = Instant::now() + RECONCILE_EVERY;
            metrics::gauge!("mike_projection_refresh_processed_generation", "projection" => self.name)
                .set(generation as f64);
        }
        self.retry_at = None;
        self.failures = 0;
        self.pending_since = None;
        metrics::gauge!("mike_projection_refresh_pending_seconds", "projection" => self.name)
            .set(0.0);
        metrics::gauge!("mike_projection_refresh_read_failed", "projection" => self.name).set(0.0);
    }

    pub(super) fn failed(&mut self, error: &PersistError) {
        self.pending();
        self.failures = self.failures.saturating_add(1);
        let seconds = 1_u64 << self.failures.saturating_sub(1).min(6);
        let delay = Duration::from_secs(seconds.min(60));
        self.retry_at = Some(Instant::now() + delay);
        metrics::counter!("mike_projection_refresh_errors_total", "projection" => self.name)
            .increment(1);
        metrics::gauge!("mike_projection_refresh_read_failed", "projection" => self.name).set(1.0);
        tracing::warn!(projection = self.name, %error, retry_seconds = delay.as_secs(),
            "state projection refresh failed; changes remain pending");
    }
}

pub(super) struct Follower {
    pub(super) feed: ChangeFeed,
    pub(super) dirty: DirtySessions,
    pub(super) name: &'static str,
    pub(super) processed: Option<i64>,
    pub(super) shutdown: CancellationToken,
}

impl Follower {
    pub(super) async fn run<R, RFut, F, Fut>(self, mut read: R, mut reload: F)
    where
        R: FnMut() -> RFut,
        RFut: Future<Output = Result<i64, PersistError>>,
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<(), PersistError>>,
    {
        let watched = [RowChangedTable::ChangeGenerations];
        let mut progress = Progress::new(self.name);
        progress.processed = self.processed;
        let mut pending = false;
        let mut force = false;
        while !self.shutdown.is_cancelled() {
            let since = self.feed.generation();
            let drained = self.dirty.drain();
            force |= drained.everything;
            pending |= drained.everything || drained.sessions.iter().any(|id| id == self.name);
            if pending {
                progress.pending();
            }
            if progress.ready() && (pending || Instant::now() >= progress.reconcile_at) {
                let result = refresh(&mut progress, force, &mut read, &mut reload).await;
                match result {
                    Ok(()) => {
                        pending = false;
                        force = false;
                    }
                    Err(error) => {
                        pending = true;
                        progress.failed(&error);
                    }
                }
            }
            tokio::select! {
                biased;
                () = self.shutdown.cancelled() => break,
                _ = self.feed.wait_for_change(&watched, since, progress.wait()) => {}
            }
        }
    }
}

async fn refresh<R, RFut, F, Fut>(
    progress: &mut Progress,
    force: bool,
    read: &mut R,
    reload: &mut F,
) -> Result<(), PersistError>
where
    R: FnMut() -> RFut,
    RFut: Future<Output = Result<i64, PersistError>>,
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<(), PersistError>>,
{
    let observed = read().await?;
    progress.source(observed);
    if force || progress.processed != Some(observed) {
        progress.pending();
        reload().await?;
    }
    progress.succeeded(Some(observed));
    Ok(())
}

#[cfg(test)]
#[path = "follower_tests.rs"]
mod tests;
