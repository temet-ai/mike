use std::sync::Arc;
use std::time::Instant;

use tokio::sync::RwLock;
use uuid::Uuid;

use super::RequestStore;
use super::models::InterceptedRequest;
use super::persistence::HeldPolicy;

#[derive(Debug, Clone)]
pub struct PlacementHold {
    until: Instant,
    rows: Vec<InterceptedRequest>,
    releasing: usize,
}

impl RequestStore {
    pub async fn hold_for_placement(
        store: &Arc<RwLock<RequestStore>>,
        req: InterceptedRequest,
        until: Instant,
    ) {
        let session_id = req.session_id.clone();
        tracing::debug!(
            request_id = %req.id,
            session_id = %session_id,
            "request held until its session is placed"
        );
        let starts_waiter = {
            let mut s = store.write().await;
            let starts = !s.held_for_placement.contains_key(&session_id);
            let hold = s
                .held_for_placement
                .entry(session_id.clone())
                .or_insert_with(|| PlacementHold {
                    until,
                    rows: Vec::new(),
                    releasing: 0,
                });
            hold.until = hold.until.min(until);
            hold.rows.push(req);
            starts
        };
        if starts_waiter {
            let store = store.clone();
            crate::observability::spans::spawn_detached(async move {
                Self::wait_for_placement(&store, &session_id).await;
            });
        }
    }

    async fn wait_for_placement(store: &Arc<RwLock<RequestStore>>, session_id: &str) {
        let session = session_id.parse::<Uuid>().ok();
        let Some(persist) = store.read().await.persist().cloned() else {
            return;
        };
        loop {
            let watch = session.map(|session| persist.watch_placement(session));
            let notified = watch.as_ref().map(|watch| watch.notify().notified());
            tokio::pin!(notified);
            if let Some(notified) = notified.as_mut().as_pin_mut() {
                notified.enable();
            }
            let Some(until) = Self::placement_deadline(store, session_id).await else {
                return;
            };
            let policy = if Instant::now() >= until || session.is_none() {
                HeldPolicy::HoldForDispatch
            } else {
                HeldPolicy::Hold
            };
            if Self::release_placement_hold(store, session_id, policy).await {
                return;
            }
            let Some(until) = Self::placement_deadline(store, session_id).await else {
                return;
            };
            let deadline = tokio::time::sleep_until(until.into());
            match notified.as_mut().as_pin_mut() {
                Some(notified) => {
                    tokio::select! {
                        () = notified => {}
                        () = deadline => {}
                    }
                }
                None => deadline.await,
            }
        }
    }

    async fn placement_deadline(
        store: &Arc<RwLock<RequestStore>>,
        session_id: &str,
    ) -> Option<Instant> {
        store
            .read()
            .await
            .held_for_placement
            .get(session_id)
            .map(|hold| hold.until)
    }

    pub async fn release_placement_hold(
        store: &Arc<RwLock<RequestStore>>,
        session_id: &str,
        policy: HeldPolicy,
    ) -> bool {
        let mut taken = {
            let mut s = store.write().await;
            match s.held_for_placement.get_mut(session_id) {
                Some(hold) => {
                    hold.releasing += hold.rows.len();
                    std::mem::take(&mut hold.rows)
                }
                None => return true,
            }
        };
        taken.sort_by_key(|req| (req.created_at, req.id.as_u64()));
        let released = taken.len();
        let mut still_held = Vec::new();
        let mut until = None;
        let mut rows = taken.into_iter();
        for req in rows.by_ref() {
            let Some(ctx) = Self::snapshot_context_for(store, req.clone()).await else {
                still_held.push(req);
                break;
            };
            if let Some(held_until) = Self::record_snapshot(store, &ctx, policy).await {
                until = Some(held_until);
                still_held.push(req);
                break;
            }
        }
        still_held.extend(rows);
        let mut s = store.write().await;
        let Some(hold) = s.held_for_placement.get_mut(session_id) else {
            return true;
        };
        hold.releasing = hold.releasing.saturating_sub(released);
        still_held.append(&mut hold.rows);
        hold.rows = still_held;
        if let Some(until) = until {
            hold.until = hold.until.min(until);
        }
        if hold.rows.is_empty() {
            s.held_for_placement.remove(session_id);
            return true;
        }
        false
    }
}

#[cfg(any(test, feature = "test-seams"))]
impl RequestStore {
    pub fn placement_hold_size(&self, session_id: &str) -> usize {
        self.held_for_placement
            .get(session_id)
            .map_or(0, |hold| hold.rows.len() + hold.releasing)
    }

    pub fn end_placement_wait(&mut self, session_id: &str) {
        if let Some(hold) = self.held_for_placement.get_mut(session_id) {
            hold.until = Instant::now();
        }
    }
}
