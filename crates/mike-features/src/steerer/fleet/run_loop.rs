use std::collections::{HashMap, VecDeque};
use std::ops::ControlFlow;
use std::time::Duration;

use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc::{self, error::TrySendError};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use super::context::{DebounceLedger, FleetArgs, FleetCtx, RequestBuffer};
use super::triggers;
use crate::circuit_breaker::CircuitBreaker;
use crate::steerer::gate::strip_harness_scaffold;
use crate::store::models::{ProxyEvent, RequestId};
use crate::worker_state::{DueReason, Ran, Skip, WorkerRecord};

const WAITING_EVERY: Duration = Duration::from_secs(60);

#[cfg(test)]
#[path = "run_loop_tests.rs"]
mod run_loop_tests;

const CIRCUIT_BREAKER_THRESHOLD: u32 = 10;

const CIRCUIT_BREAKER_COOLDOWN_BASE_SECS: u64 = 30;

const CIRCUIT_BREAKER_COOLDOWN_MAX_SECS: u64 = 600;

const FLEET_QUEUE_CAPACITY: usize = 4096;

pub(super) const PENDING_REQUEST_CAP: usize = 1024;

enum NextEvent {
    Event(Box<ProxyEvent>),
    Skip,
    Stop,
}

fn log_broadcast_lagged(skipped: u64) {
    warn!(skipped, "steerer fleet: broadcast lagged — skipped events");
}

fn log_broadcast_closed() {
    info!("steerer fleet: broadcast closed");
}

pub(super) fn is_fleet_event(event: &ProxyEvent) -> bool {
    matches!(
        event,
        ProxyEvent::ResponseComplete { .. }
            | ProxyEvent::DiagnosticReady { .. }
            | ProxyEvent::UserPromptReady { .. }
    )
}

fn fleet_event_request_id(event: &ProxyEvent) -> Option<u64> {
    match event {
        ProxyEvent::ResponseComplete { id, .. } | ProxyEvent::DiagnosticReady { id, .. } => {
            Some(id.as_u64())
        }
        ProxyEvent::UserPromptReady { request_id, .. } => Some(request_id.as_u64()),
        _ => None,
    }
}

fn enqueue_fleet_event(tx: &mpsc::Sender<ProxyEvent>, event: ProxyEvent) -> ControlFlow<()> {
    match tx.try_send(event) {
        Ok(()) => ControlFlow::Continue(()),
        Err(TrySendError::Full(dropped)) => {
            warn!(
                request_id = fleet_event_request_id(&dropped),
                "steerer fleet: queue full — turn event dropped"
            );
            ControlFlow::Continue(())
        }
        Err(TrySendError::Closed(_)) => ControlFlow::Break(()),
    }
}

pub(super) async fn forward_fleet_events(
    mut rx: broadcast::Receiver<ProxyEvent>,
    tx: mpsc::Sender<ProxyEvent>,
    shutdown: CancellationToken,
) {
    loop {
        let received = tokio::select! {
            biased;
            _ = shutdown.cancelled() => return,
            received = rx.recv() => received,
        };
        match received {
            Ok(event) if is_fleet_event(&event) => {
                if enqueue_fleet_event(&tx, event).is_break() {
                    return;
                }
            }
            Ok(_) => {}
            Err(RecvError::Lagged(n)) => log_broadcast_lagged(n),
            Err(RecvError::Closed) => {
                log_broadcast_closed();
                return;
            }
        }
    }
}

#[derive(Default)]
pub(super) struct PendingRequests {
    pub(super) buf: HashMap<u64, RequestBuffer>,
    order: VecDeque<u64>,
}

impl PendingRequests {
    pub(super) fn entry(&mut self, raw_id: u64, cap: usize) -> &mut RequestBuffer {
        if !self.buf.contains_key(&raw_id) {
            self.evict_to(cap.saturating_sub(1));
            self.order.push_back(raw_id);
        }
        self.buf.entry(raw_id).or_default()
    }

    fn evict_to(&mut self, keep: usize) {
        while self.buf.len() > keep {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.buf.remove(&oldest);
        }
        if self.order.len() > keep.saturating_mul(2).max(1) {
            let buf = &self.buf;
            self.order.retain(|id| buf.contains_key(id));
        }
    }
}

async fn recv_next_event(rx: &mut mpsc::Receiver<ProxyEvent>, ctx: &FleetCtx) -> NextEvent {
    let Some(event) = rx.recv().await else {
        return NextEvent::Stop;
    };
    if !ctx.toggles.toggles().steerer {
        return NextEvent::Skip;
    }
    NextEvent::Event(Box::new(event))
}

async fn fleet_tick(
    rx: &mut mpsc::Receiver<ProxyEvent>,
    ctx: &FleetCtx,
    debounce: &mut HashMap<(String, i64), DebounceLedger>,
    request_buf: &mut PendingRequests,
    breaker: &mut CircuitBreaker,
    record: &WorkerRecord,
) -> ControlFlow<()> {
    tokio::select! {
        biased;
        _ = ctx.shutdown.cancelled() => {
            info!("steerer fleet: shutdown");
            ControlFlow::Break(())
        }
        next = recv_next_event(rx, ctx) => {
            on_next_event(next, ctx, debounce, request_buf, breaker, record).await
        }
        () = tokio::time::sleep(WAITING_EVERY) => {
            record.waiting();
            ControlFlow::Continue(())
        }
    }
}

async fn on_next_event(
    next: NextEvent,
    ctx: &FleetCtx,
    debounce: &mut HashMap<(String, i64), DebounceLedger>,
    request_buf: &mut PendingRequests,
    breaker: &mut CircuitBreaker,
    record: &WorkerRecord,
) -> ControlFlow<()> {
    match next {
        NextEvent::Event(event) => {
            record.started();
            handle_event(*event, ctx, debounce, request_buf, breaker).await;
            record
                .ran(Ran::scheduled(false, DueReason::Scheduled))
                .await;
            ControlFlow::Continue(())
        }
        NextEvent::Skip => {
            record.skipped(Skip::ToggleOff);
            ControlFlow::Continue(())
        }
        NextEvent::Stop => ControlFlow::Break(()),
    }
}

pub async fn run_fleet(args: FleetArgs) {
    let FleetArgs {
        rx,
        event_tx,
        store,
        persist,
        steerer_registry,
        llm,
        key_slot,
        toggles,
        config,
        shutdown,
        remote_control_streams,
        injection_gate,
        settings,
        live_config,
    } = args;

    let (fleet_tx, mut fleet_rx) = mpsc::channel(FLEET_QUEUE_CAPACITY);
    tokio::spawn(forward_fleet_events(rx, fleet_tx, shutdown.clone()));

    let mut ctx = FleetCtx {
        event_tx,
        store,
        persist,
        steerer_registry,
        llm,
        key_slot,
        toggles,
        config,
        shutdown,
        remote_control_streams,
        injection_gate,
        settings,
    };

    let mut debounce: HashMap<(String, i64), DebounceLedger> = HashMap::new();
    let mut request_buf = PendingRequests::default();

    let mut breaker = CircuitBreaker::new(
        CIRCUIT_BREAKER_THRESHOLD,
        Duration::from_secs(CIRCUIT_BREAKER_COOLDOWN_BASE_SECS),
        Duration::from_secs(CIRCUIT_BREAKER_COOLDOWN_MAX_SECS),
    );

    let record = crate::worker_state::record(ctx.persist.as_ref(), crate::steerer::WORKER).await;

    info!("steerer fleet: started");

    loop {
        refresh_live_steerer(&mut ctx, live_config.as_deref());
        if fleet_tick(
            &mut fleet_rx,
            &ctx,
            &mut debounce,
            &mut request_buf,
            &mut breaker,
            &record,
        )
        .await
        .is_break()
        {
            break;
        }
    }
}

fn refresh_live_steerer(ctx: &mut FleetCtx, live_config: Option<&crate::config::live::LiveConfig>) {
    let Some(live_config) = live_config else {
        return;
    };
    let live = live_config.load();
    if live.steerer.request_timeout_secs != ctx.config.request_timeout_secs {
        ctx.llm = ctx
            .llm
            .with_timeout(Duration::from_secs(live.steerer.request_timeout_secs));
    }
    ctx.config.clone_from(&live.steerer);
}

async fn handle_response_complete(
    id: RequestId,
    stop_reason: Option<String>,
    ctx: &FleetCtx,
    debounce: &mut HashMap<(String, i64), DebounceLedger>,
    request_buf: &mut PendingRequests,
    breaker: &mut CircuitBreaker,
) {
    let raw_id = id.as_u64();
    let entry = request_buf.entry(raw_id, PENDING_REQUEST_CAP);
    entry.response_complete = true;
    entry.stop_reason = stop_reason;

    {
        let guard = ctx.store.read().await;
        if let Some(req) = guard.get(&id) {
            entry.session_id = Some(req.session_id.clone());
            entry.last_user_message = Some(strip_harness_scaffold(&req.last_user_message));
        }
    }

    if let Some(sid) = entry.session_id.clone() {
        crate::state_store::session_memos()
            .reload_worker_kinds(&sid, crate::state_store::WORKER_READ_BUDGET)
            .await;
        let registry = ctx.steerer_registry.load_full();
        for s in registry.steerers.iter() {
            if let Some(ledger) = super::context::ledger_for(debounce, &sid, s.id) {
                ledger.tick();
            }
        }
    }

    if entry.is_ready() {
        triggers::evaluate_and_maybe_fire(raw_id, ctx, debounce, &mut request_buf.buf, breaker)
            .await;
    }
}

struct DiagnosticReadyEvent {
    id: RequestId,
    count: usize,
    accumulated_text: String,
}

async fn handle_diagnostic_ready(
    event: DiagnosticReadyEvent,
    ctx: &FleetCtx,
    debounce: &mut HashMap<(String, i64), DebounceLedger>,
    request_buf: &mut PendingRequests,
    breaker: &mut CircuitBreaker,
) {
    let DiagnosticReadyEvent {
        id,
        count,
        accumulated_text,
    } = event;
    let raw_id = id.as_u64();
    let entry = request_buf.entry(raw_id, PENDING_REQUEST_CAP);

    if !accumulated_text.is_empty() {
        entry.accumulated_text = Some(accumulated_text);
    }

    if count == 0 {
        entry.diagnostics = Some(Vec::new());
    } else {
        let diagnostics = {
            let guard = ctx.store.read().await;
            guard
                .get(&id)
                .map(|req| req.diagnostics.clone())
                .unwrap_or_default()
        };
        entry.diagnostics = Some(diagnostics);
    }

    if entry.is_ready() {
        triggers::evaluate_and_maybe_fire(raw_id, ctx, debounce, &mut request_buf.buf, breaker)
            .await;
    }
}

async fn handle_event(
    event: ProxyEvent,
    ctx: &FleetCtx,
    debounce: &mut HashMap<(String, i64), DebounceLedger>,
    request_buf: &mut PendingRequests,
    breaker: &mut CircuitBreaker,
) {
    match event {
        ProxyEvent::ResponseComplete {
            id, stop_reason, ..
        } => {
            handle_response_complete(id, stop_reason, ctx, debounce, request_buf, breaker).await;
        }

        ProxyEvent::DiagnosticReady {
            id,
            count,
            accumulated_text,
        } => {
            handle_diagnostic_ready(
                DiagnosticReadyEvent {
                    id,
                    count,
                    accumulated_text,
                },
                ctx,
                debounce,
                request_buf,
                breaker,
            )
            .await;
        }

        ProxyEvent::UserPromptReady {
            request_id,
            session_id,
            user_text,
        } => {
            let raw_id = request_id.as_u64();
            let stripped = strip_harness_scaffold(&user_text);
            if !stripped.is_empty() {
                triggers::evaluate_user_prompt_triggers(
                    raw_id, session_id, stripped, ctx, debounce, breaker,
                )
                .await;
            }
        }

        _ => {}
    }
}
