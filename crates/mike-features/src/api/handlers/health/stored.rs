use super::*;
use arc_swap::ArcSwapOption;
use std::sync::Arc;
use std::time::Duration;

pub const REFRESH_INTERVAL: Duration = Duration::from_secs(60);
pub const REFRESH_READ_DEADLINE: Duration = Duration::from_secs(20);

pub const WORKER: crate::worker_state::WorkerSpec = crate::worker_state::WorkerSpec::new(
    "health_refresher",
    crate::worker_state::Cadence::Every(REFRESH_INTERVAL),
);

#[derive(Clone, Debug, PartialEq)]
pub struct Stored<T> {
    pub value: T,
    pub refreshed_at: chrono::DateTime<chrono::Utc>,
}

impl<T> Stored<T> {
    pub fn age_secs(&self, now: chrono::DateTime<chrono::Utc>) -> i64 {
        (now - self.refreshed_at).num_seconds().max(0)
    }
}

pub fn renew<T: Clone>(
    previous: Option<&Stored<T>>,
    fresh: Option<T>,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<Stored<T>> {
    match fresh {
        Some(value) => Some(Stored {
            value,
            refreshed_at: now,
        }),
        None => previous.cloned(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurnCounts {
    pub closed_unembedded: Option<i64>,
    pub open_unembedded: Option<i64>,
}

pub const TURNS_MAX_AGE_SECS: i64 = 900;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurnsMark {
    pub newest_capture: Option<chrono::DateTime<chrono::Utc>>,
    pub writes: u64,
    pub read_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, PartialEq)]
pub enum TurnsRead {
    Query,
    Keep(TurnCounts, TurnsMark),
}

pub fn plan_turns_read(
    previous: &StoredSections,
    newest_capture: Option<chrono::DateTime<chrono::Utc>>,
    writes: u64,
    now: chrono::DateTime<chrono::Utc>,
) -> TurnsRead {
    match (&previous.turns, previous.turns_through) {
        (Some(stored), Some(through))
            if through.newest_capture == newest_capture
                && through.writes == writes
                && (now - through.read_at).num_seconds() < TURNS_MAX_AGE_SECS =>
        {
            TurnsRead::Keep(stored.value, through)
        }
        _ => TurnsRead::Query,
    }
}

fn complete_mark(counts: Option<TurnCounts>, mark: TurnsMark) -> Option<TurnsMark> {
    counts
        .filter(|c| c.closed_unembedded.is_some() && c.open_unembedded.is_some())
        .map(|_| mark)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoredSections {
    pub knowledge: Option<Stored<serde_json::Value>>,
    pub turns: Option<Stored<TurnCounts>>,
    pub turns_through: Option<TurnsMark>,
    pub capture_activity: Option<Stored<Vec<gap::SessionActivity>>>,
    /// The newest capture this process had written when `capture_activity` was read.
    pub capture_activity_through: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Default)]
pub struct Readings {
    pub knowledge: Option<serde_json::Value>,
    pub turns: Option<TurnCounts>,
    pub turns_through: Option<TurnsMark>,
    pub capture_activity: Option<Vec<gap::SessionActivity>>,
    pub capture_activity_through: Option<chrono::DateTime<chrono::Utc>>,
}

/// What the refresher does for the capture-activity section. Its answer can
/// change only when this proxy writes a capture (a gap needs a sidecar request
/// captured here), so the query runs only after a new local capture.
#[derive(Debug, PartialEq)]
pub enum ActivityRead {
    Query,
    Empty,
    Keep(Vec<gap::SessionActivity>),
}

pub fn plan_activity_read(
    previous: &StoredSections,
    newest_capture: Option<chrono::DateTime<chrono::Utc>>,
    now: chrono::DateTime<chrono::Utc>,
) -> ActivityRead {
    let Some(newest) = newest_capture else {
        return ActivityRead::Query;
    };
    let since = now - chrono::Duration::seconds(gap::CAPTURE_GAP_LOOKBACK_SECS);
    if newest <= since {
        return ActivityRead::Empty;
    }
    match (
        &previous.capture_activity,
        previous.capture_activity_through,
    ) {
        (Some(stored), Some(through)) if newest <= through => ActivityRead::Keep(
            stored
                .value
                .iter()
                .filter(|row| row.last_sidecar_at.is_some_and(|at| at > since))
                .cloned()
                .collect(),
        ),
        _ => ActivityRead::Query,
    }
}

impl StoredSections {
    pub fn renewed(
        &self,
        readings: Readings,
        now: chrono::DateTime<chrono::Utc>,
    ) -> StoredSections {
        let capture_activity_through = if readings.capture_activity.is_some() {
            readings.capture_activity_through
        } else {
            self.capture_activity_through
        };
        let turns_through = if readings.turns.is_some() {
            readings.turns_through
        } else {
            self.turns_through
        };
        StoredSections {
            knowledge: renew(self.knowledge.as_ref(), readings.knowledge, now),
            turns: renew(self.turns.as_ref(), readings.turns, now),
            turns_through,
            capture_activity: renew(
                self.capture_activity.as_ref(),
                readings.capture_activity,
                now,
            ),
            capture_activity_through,
        }
    }
}

static STORED: ArcSwapOption<StoredSections> = ArcSwapOption::const_empty();

pub fn current() -> Arc<StoredSections> {
    STORED.load_full().unwrap_or_default()
}

pub fn publish(sections: StoredSections) {
    STORED.store(Some(Arc::new(sections)));
}

pub async fn refresh_on_ticks<S, F, Fut>(
    shutdown: tokio_util::sync::CancellationToken,
    mut ticks: S,
    mut refresh: F,
) where
    S: tokio_stream::Stream + Unpin,
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    use tokio_stream::StreamExt;
    loop {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => break,
            tick = ticks.next() => {
                if tick.is_none() {
                    break;
                }
                refresh().await;
            }
        }
    }
}

fn refresh_ticks(interval: Duration) -> tokio_stream::wrappers::IntervalStream {
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tokio_stream::wrappers::IntervalStream::new(ticker)
}

fn read_failed<T>(error: &impl std::fmt::Display, what: &'static str) -> Option<T> {
    tracing::warn!(%error, what, "health refresher: read failed");
    None
}

fn read_timed_out<T>(what: &'static str) -> Option<T> {
    tracing::warn!(what, "health refresher: read timed out");
    None
}

async fn read_bounded<T>(
    work: impl std::future::Future<Output = Result<T, impl std::fmt::Display>>,
    deadline: impl std::future::Future<Output = ()>,
    what: &'static str,
) -> Option<T> {
    match probe::bounded(work, deadline).await {
        probe::Bounded::Done(Ok(value)) => Some(value),
        probe::Bounded::Done(Err(error)) => read_failed(&error, what),
        probe::Bounded::TimedOut => read_timed_out(what),
    }
}

fn read_deadline() -> tokio::time::Sleep {
    tokio::time::sleep(REFRESH_READ_DEADLINE)
}

async fn read_turns(persist: &crate::store::persistence::PersistHandle) -> Option<TurnCounts> {
    let closed = read_bounded(
        persist.count_pending_embedding_turns(),
        read_deadline(),
        "closed turns",
    )
    .await;
    let open = read_bounded(
        persist.count_open_unembedded_turns(),
        read_deadline(),
        "open turns",
    )
    .await;
    if closed.is_none() && open.is_none() {
        return None;
    }
    Some(TurnCounts {
        closed_unembedded: closed,
        open_unembedded: open,
    })
}

async fn read_turns_when_changed(
    persist: &crate::store::persistence::PersistHandle,
    newest_capture: Option<chrono::DateTime<chrono::Utc>>,
) -> (Option<TurnCounts>, Option<TurnsMark>) {
    let now = chrono::Utc::now();
    let writes = persist.turn_count_writes();
    match plan_turns_read(&current(), newest_capture, writes, now) {
        TurnsRead::Keep(counts, mark) => (Some(counts), Some(mark)),
        TurnsRead::Query => {
            let counts = read_turns(persist).await;
            let mark = TurnsMark {
                newest_capture,
                writes,
                read_at: now,
            };
            (counts, complete_mark(counts, mark))
        }
    }
}

async fn read_knowledge(state: &AppState) -> Option<serde_json::Value> {
    if !state.embedding_service().is_enabled() {
        return None;
    }
    match probe::within(
        crate::api::project_knowledge::embedding_capability(&state.knowledge_state()),
        REFRESH_READ_DEADLINE,
    )
    .await
    {
        probe::Bounded::Done(row) => Some(serde_json::json!(row)),
        probe::Bounded::TimedOut => {
            tracing::warn!("health refresher: knowledge coverage timed out");
            None
        }
    }
}

async fn read_activity(
    persist: &crate::store::persistence::PersistHandle,
    newest_capture: Option<chrono::DateTime<chrono::Utc>>,
) -> Option<Vec<gap::SessionActivity>> {
    let now = chrono::Utc::now();
    match plan_activity_read(&current(), newest_capture, now) {
        ActivityRead::Query => gap::read_activity(persist, now).await,
        ActivityRead::Empty => Some(Vec::new()),
        ActivityRead::Keep(rows) => Some(rows),
    }
}

pub async fn read_all(
    state: &AppState,
    newest_capture: Option<chrono::DateTime<chrono::Utc>>,
) -> Readings {
    let Some(persist) = state.persist() else {
        return Readings::default();
    };
    let (turns, turns_through) = read_turns_when_changed(persist, newest_capture).await;
    Readings {
        knowledge: read_knowledge(state).await,
        turns,
        turns_through,
        capture_activity: read_activity(persist, newest_capture).await,
        capture_activity_through: newest_capture,
    }
}

pub async fn read_capture_outage(
    state: &AppState,
) -> Option<(
    capture_outage::OutageReading,
    Option<chrono::DateTime<chrono::Utc>>,
)> {
    let capture_pool = state.persist().map(|p| p.capture());
    let writes = capture_pool
        .as_ref()
        .map(|p| p.take_capture_write_counts())
        .unwrap_or_default();
    let (reachable, capture) = tokio::join!(
        probe_capture_pool(capture_pool.as_ref(), writes),
        probe::probe_latest_capture(capture_pool.as_ref(), probe::CAPABILITY_PROBE_DEADLINE),
    );
    if reachable == probe::ProbeState::NotConfigured {
        return None;
    }
    let newest_capture = capture.1;
    let persistence = persistence_health(state, reachable, capture);
    let reading = outage_reading(reachable, persistence.capture_stalled);
    Some((reading, newest_capture))
}

async fn probe_capture_pool(
    capture_pool: Option<&crate::store::persistence::PersistHandle>,
    writes: crate::store::persistence::CaptureWriteCounts,
) -> probe::ProbeState {
    if writes.show_captures_saved() {
        return probe::ProbeState::Ok;
    }
    probe::probe_persistence(capture_pool, probe::CAPABILITY_PROBE_DEADLINE).await
}

/// Notes a capture outage and returns the newest capture this process wrote.
pub async fn note_capture_outage(state: &AppState) -> Option<chrono::DateTime<chrono::Utc>> {
    let (reading, newest_capture) = read_capture_outage(state).await?;
    match capture_outage::note_reading(reading) {
        Some(event) => super::database_row::write(state, &event),
        None if reading == capture_outage::OutageReading::Healthy => {
            super::database_row::end_earlier_down(state);
        }
        None => {}
    }
    newest_capture
}

fn outage_reading(
    reachable: probe::ProbeState,
    capture_stalled: bool,
) -> capture_outage::OutageReading {
    use capture_outage::OutageReading;
    match reachable {
        probe::ProbeState::Failed => OutageReading::Failing("the database does not answer"),
        _ if capture_stalled => OutageReading::Failing("captures are not being written"),
        probe::ProbeState::TimedOut => {
            let pressure = mike_base::web_base::db_pressure::describe();
            tracing::warn!(
                pool = "capture",
                pressure,
                "health: the database is slow to answer"
            );
            OutageReading::Slow
        }
        _ => OutageReading::Healthy,
    }
}

pub async fn refresh_once(state: &AppState) {
    super::observe(state).await;
    let newest_capture = note_capture_outage(state).await;
    let readings = read_all(state, newest_capture).await;
    let next = current().renewed(readings, chrono::Utc::now());
    publish(next);
}

async fn refresh_recorded(state: &AppState, record: &crate::worker_state::WorkerRecord) {
    record.started();
    refresh_once(state).await;
    record
        .ran(crate::worker_state::Ran::scheduled(
            false,
            crate::worker_state::DueReason::Scheduled,
        ))
        .await;
}

pub fn spawn_health_refresher(state: &AppState) {
    if state.persist().is_none() {
        return;
    }
    let owned = state.clone();
    let shutdown = state.shutdown();
    state.tracker.spawn(async move {
        let record = crate::worker_state::record(owned.persist(), WORKER).await;
        refresh_on_ticks(shutdown, refresh_ticks(REFRESH_INTERVAL), || {
            refresh_recorded(&owned, &record)
        })
        .await;
    });
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod outage_pool_tests;

#[cfg(test)]
mod turns_tests;
