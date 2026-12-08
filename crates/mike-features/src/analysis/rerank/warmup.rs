use std::time::{Duration, Instant};

use tokio::sync::broadcast::{self, error::RecvError};
use tokio_util::sync::CancellationToken;

use super::RerankService;
use crate::state::AppState;
use crate::store::models::{ProxyEvent, RowChangedOp, RowChangedTable};
use crate::worker_state::{Cadence, DueReason, Ran, Skip, WorkerRecord, WorkerSpec};

pub const WARMUP_WINDOW: Duration = Duration::from_secs(60);

pub const WORKER: WorkerSpec = WorkerSpec::new("rerank_warmup", Cadence::Event { backstop: None });

const WAITING_EVERY: Duration = Duration::from_secs(60);

pub struct WarmGate {
    window: Duration,
    last: Option<Instant>,
}

impl WarmGate {
    pub fn new(window: Duration) -> Self {
        Self { window, last: None }
    }

    pub fn permit(&mut self, now: Instant) -> bool {
        let open = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= self.window);
        if open {
            self.last = Some(now);
        }
        open
    }
}

pub fn spawn_rerank_warmup(state: &AppState) {
    let events = state.event_tx.subscribe();
    let service = state.rerank_service();
    let shutdown = state.shutdown();
    let persist = state.persist().cloned();
    state.tracker.spawn(async move {
        let record = crate::worker_state::record(persist.as_ref(), WORKER).await;
        run_recorded(events, service, WARMUP_WINDOW, shutdown, &record).await;
    });
}

pub async fn run(
    events: broadcast::Receiver<ProxyEvent>,
    service: RerankService,
    window: Duration,
    shutdown: CancellationToken,
) {
    run_recorded(
        events,
        service,
        window,
        shutdown,
        &WorkerRecord::detached(WORKER),
    )
    .await;
}

async fn run_recorded(
    mut events: broadcast::Receiver<ProxyEvent>,
    service: RerankService,
    window: Duration,
    shutdown: CancellationToken,
    record: &WorkerRecord,
) {
    let mut gate = WarmGate::new(window);
    loop {
        let received = tokio::select! {
            biased;
            () = shutdown.cancelled() => break,
            received = events.recv() => received,
            () = tokio::time::sleep(WAITING_EVERY) => {
                record.waiting();
                continue;
            }
        };
        match received {
            Ok(event) if starts_a_session(&event) => warm(&service, &mut gate, record).await,
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => break,
        }
    }
}

fn starts_a_session(event: &ProxyEvent) -> bool {
    matches!(
        event,
        ProxyEvent::RowChanged {
            table: RowChangedTable::Sessions,
            op: RowChangedOp::Insert,
            ..
        }
    )
}

async fn warm(service: &RerankService, gate: &mut WarmGate, record: &WorkerRecord) {
    if !service.is_enabled() {
        record.skipped(Skip::DisabledSetting);
        return;
    }
    if !gate.permit(Instant::now()) {
        return;
    }
    record.started();
    let health = service.health().await;
    tracing::debug!(?health, "rerank warm-up: asked the reranker for its health");
    record
        .ran(Ran::scheduled(false, DueReason::Scheduled))
        .await;
}
