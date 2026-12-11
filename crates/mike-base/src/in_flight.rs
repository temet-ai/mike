use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use dashmap::DashMap;
use thiserror::Error;
use tokio::sync::{RwLock, broadcast};

use crate::store::RequestStore;
use crate::store::models::{ProxyEvent, RequestId};
use crate::store::persistence::request_lifecycle_close::AbortCause;

#[derive(Debug, Clone)]
pub struct InFlightRecord {
    pub session_id: String,
    pub started_at: Instant,
    pub event_tx: broadcast::Sender<ProxyEvent>,
}

impl InFlightRecord {
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn elapsed(&self) -> std::time::Duration {
        self.started_at.elapsed()
    }

    pub fn event_tx(&self) -> &broadcast::Sender<ProxyEvent> {
        &self.event_tx
    }
}

#[derive(Debug, Error)]
#[error("in-flight registry at capacity: {current}/{max}")]
pub struct CapacityError {
    pub current: usize,
    pub max: usize,
}

#[derive(Debug, Clone, Default)]
pub struct InFlightRegistry {
    inner: Arc<DashMap<RequestId, InFlightRecord>>,
    max: Arc<AtomicUsize>,
}

impl InFlightRegistry {
    #[cfg(test)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(max: usize) -> Self {
        Self {
            inner: Arc::new(DashMap::new()),
            max: Arc::new(AtomicUsize::new(max)),
        }
    }

    pub fn set_max(&self, max: usize) {
        self.max.store(max, Ordering::Relaxed);
    }

    pub fn max(&self) -> usize {
        self.max.load(Ordering::Relaxed)
    }

    pub fn register(&self, id: RequestId, record: InFlightRecord) -> Result<(), CapacityError> {
        let max = self.max();
        if max > 0 {
            let current = self.inner.len();
            if current >= max {
                return Err(CapacityError { current, max });
            }
        }
        self.inner.insert(id, record);
        Ok(())
    }

    pub fn get(&self, id: RequestId) -> Option<InFlightRecord> {
        self.inner.get(&id).map(|r| r.value().clone())
    }

    pub fn remove(&self, id: RequestId) {
        self.inner.remove(&id);
    }

    pub fn len(&self) -> usize {
        self.inner.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[cfg(test)]
    pub fn snapshot_ids(&self) -> Vec<RequestId> {
        self.inner.iter().map(|r| *r.key()).collect()
    }

    pub fn busy_session_ids(&self) -> std::collections::HashSet<String> {
        self.inner
            .iter()
            .map(|r| r.value().session_id.clone())
            .collect()
    }

    pub fn is_session_busy(&self, session_uuid: &str) -> bool {
        self.inner
            .iter()
            .any(|r| r.value().session_id == session_uuid)
    }
}

pub struct InFlightGuard {
    registry: Arc<InFlightRegistry>,
    store: Arc<RwLock<RequestStore>>,
    request_id: RequestId,
    armed: bool,
    cause: AbortCause,
}

impl InFlightGuard {
    pub fn new(
        registry: Arc<InFlightRegistry>,
        store: Arc<RwLock<RequestStore>>,
        request_id: RequestId,
    ) -> Self {
        Self {
            registry,
            store,
            request_id,
            armed: true,
            cause: AbortCause::ClientCancelled,
        }
    }

    pub fn forget(mut self) {
        self.armed = false;
    }

    pub fn mark_upstream_failed(&mut self) {
        self.cause = AbortCause::UpstreamFailed;
    }

    #[cfg(test)]
    pub(crate) fn abort_cause(&self) -> AbortCause {
        self.cause
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let registry = self.registry.clone();
        let store = self.store.clone();
        let request_id = self.request_id;
        let cause = self.cause;
        if tokio::runtime::Handle::try_current().is_err() {
            registry.remove(request_id);
            return;
        }
        tokio::spawn(async move {
            {
                let mut s = store.write().await;
                s.mark_aborted_if_non_terminal(
                    request_id,
                    "aborted: cleanup-on-drop before terminal event",
                );
            }
            crate::store::RequestStore::close_aborted_request_in_db(&store, request_id, cause)
                .await;
            registry.remove(request_id);
        });
    }
}

#[cfg(test)]
#[path = "in_flight_tests.rs"]
pub mod in_flight_tests;
