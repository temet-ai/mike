use std::collections::{HashMap, VecDeque};
use std::ops::ControlFlow;

use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc::{self, error::TrySendError};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use super::context::RequestBuffer;
use crate::store::models::ProxyEvent;

#[cfg(test)]
#[path = "run_loop_tests.rs"]
mod run_loop_tests;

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
