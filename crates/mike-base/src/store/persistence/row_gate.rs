use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::watch;

use super::{PersistError, PersistHandle};
use crate::store::models::RequestId;

pub type RowWriteFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;
pub type RowWrite = Box<dyn FnOnce(PersistHandle, i64) -> RowWriteFuture + Send + 'static>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Written(i64),
    NotHeld,
    Pending,
    HeldForDispatch,
    HeldForPlacement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowHold {
    Dispatch,
    Placement,
}

impl RowHold {
    fn state(hold: Option<Self>) -> RowState {
        match hold {
            Some(Self::Dispatch) => RowState::HeldForDispatch,
            Some(Self::Placement) => RowState::HeldForPlacement,
            None => RowState::Pending,
        }
    }
}

struct Held {
    queued: Vec<RowWrite>,
    written: watch::Sender<Option<i64>>,
    hold: Option<RowHold>,
}

impl Held {
    fn new() -> Self {
        Self {
            queued: Vec::new(),
            written: watch::Sender::new(None),
            hold: None,
        }
    }
}

#[derive(Default)]
pub struct RowGate {
    held: Mutex<HashMap<u64, Held>>,
}

impl RowGate {
    fn with<T>(&self, f: impl FnOnce(&mut HashMap<u64, Held>) -> T) -> T {
        let mut guard = self.held.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }
}

impl PersistHandle {
    fn row_gate(&self) -> std::sync::Arc<RowGate> {
        self.memo::<RowGate>()
    }

    pub fn hold_request_row(&self, key: RequestId) {
        self.row_gate().with(|held| {
            held.entry(key.as_u64()).or_insert_with(Held::new);
        });
    }

    pub fn request_row_pending(&self, key: RequestId) -> bool {
        self.row_gate()
            .with(|held| held.contains_key(&key.as_u64()))
    }

    pub fn request_row_state(&self, key: RequestId) -> RowState {
        self.row_gate().with(|held| {
            held.get(&key.as_u64())
                .map_or(RowState::NotHeld, |entry| RowHold::state(entry.hold))
        })
    }

    fn mark_hold(&self, key: RequestId, hold: Option<RowHold>) {
        self.row_gate().with(|held| {
            if let Some(entry) = held.get_mut(&key.as_u64()) {
                entry.hold = hold;
            }
        });
    }

    pub fn mark_held_for_dispatch(&self, key: RequestId, held_for_dispatch: bool) {
        self.mark_hold(key, held_for_dispatch.then_some(RowHold::Dispatch));
    }

    pub fn mark_held_for_placement(&self, key: RequestId) {
        self.mark_hold(key, Some(RowHold::Placement));
    }

    pub fn after_request_row(&self, key: RequestId, write: RowWrite) {
        let write = self
            .row_gate()
            .with(|held| match held.get_mut(&key.as_u64()) {
                Some(entry) => {
                    entry.queued.push(write);
                    None
                }
                None => Some(write),
            });
        if let Some(write) = write {
            let Ok(row_id) = i64::try_from(key.as_u64()) else {
                tracing::warn!(
                    request_id = %key,
                    "a write waiting on a request row that was never recorded is dropped"
                );
                return;
            };
            crate::observability::spans::spawn_detached(write(self.clone(), row_id));
        }
    }

    pub async fn when_request_row(&self, key: RequestId, write: RowWrite) {
        let write = self
            .row_gate()
            .with(|held| match held.get_mut(&key.as_u64()) {
                Some(entry) => {
                    entry.queued.push(write);
                    None
                }
                None => Some(write),
            });
        let Some(write) = write else {
            return;
        };
        match i64::try_from(key.as_u64()) {
            Ok(row_id) => write(self.clone(), row_id).await,
            Err(_) => tracing::warn!(
                request_id = %key,
                "a write waiting on a request row that was never recorded is dropped"
            ),
        }
    }

    pub fn defer_until_request_row<F, Fut>(
        &self,
        request_id: i64,
        what: &'static str,
        write: F,
    ) -> bool
    where
        F: FnOnce(PersistHandle, i64) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), PersistError>> + Send + 'static,
    {
        let key = RequestId::from_raw(request_id as u64);
        if !self.request_row_pending(key) {
            return false;
        }
        self.after_request_row(
            key,
            Box::new(move |handle, row_id| {
                Box::pin(async move {
                    if let Err(error) = write(handle, row_id).await {
                        tracing::warn!(
                            request_id = row_id,
                            what,
                            error = %error,
                            "a write that waited on its request row failed"
                        );
                    }
                })
            }),
        );
        true
    }

    pub async fn request_row_written(&self, key: RequestId, row_id: i64) {
        let Some(entry) = self.row_gate().with(|held| held.remove(&key.as_u64())) else {
            return;
        };
        entry.written.send_replace(Some(row_id));
        for write in entry.queued {
            write(self.clone(), row_id).await;
        }
    }

    pub fn request_row_abandoned(&self, key: RequestId) {
        let Some(entry) = self.row_gate().with(|held| held.remove(&key.as_u64())) else {
            return;
        };
        if !entry.queued.is_empty() {
            tracing::warn!(
                request_id = %key,
                dropped = entry.queued.len(),
                "writes that waited on a request row that will not be recorded are dropped"
            );
        }
    }

    pub async fn wait_for_request_row(&self, key: RequestId, within: Duration) -> RowState {
        let watched = self.row_gate().with(|held| {
            held.get(&key.as_u64())
                .map(|entry| (entry.written.subscribe(), entry.hold))
        });
        let Some((mut written, hold)) = watched else {
            return RowState::NotHeld;
        };
        if hold.is_some() {
            return RowHold::state(hold);
        }
        match tokio::time::timeout(within, written.wait_for(Option::is_some)).await {
            Ok(Ok(row)) => row.map_or(RowState::Pending, RowState::Written),
            Ok(Err(_)) => RowState::NotHeld,
            Err(_) => RowState::Pending,
        }
    }
}

#[cfg(test)]
#[path = "row_gate_tests.rs"]
mod tests;
