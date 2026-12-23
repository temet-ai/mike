use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::RwLock;

use super::RequestStore;
use super::models::InterceptedRequest;
use super::persistence::{HeldPolicy, PersistHandle, Recorded, capture_retry};

pub const HOLD_LIMIT: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone)]
pub struct HeldRequest {
    since: Instant,
    req: InterceptedRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    Resolvable,
    Everything,
}

impl RequestStore {
    pub async fn hold_for_dispatch(store: &Arc<RwLock<RequestStore>>, req: InterceptedRequest) {
        let session_id = req.session_id.clone();
        tracing::debug!(
            request_id = %req.id,
            session_id = %session_id,
            "subagent request held until its dispatch is known"
        );
        {
            let mut s = store.write().await;
            s.held_for_dispatch
                .entry(session_id.clone())
                .or_default()
                .push(HeldRequest {
                    since: Instant::now(),
                    req,
                });
        }
        let store = store.clone();
        crate::observability::spans::spawn_detached(async move {
            tokio::time::sleep(HOLD_LIMIT).await;
            Self::release_held(&store, &session_id, Release::Resolvable).await;
        });
    }

    pub async fn release_held(
        store: &Arc<RwLock<RequestStore>>,
        session_id: &str,
        release: Release,
    ) {
        let (persist, mut taken) = {
            let mut s = store.write().await;
            let Some(persist) = s.persist().cloned() else {
                return;
            };
            (
                persist,
                s.held_for_dispatch.remove(session_id).unwrap_or_default(),
            )
        };
        taken.sort_by_key(|held| (held.req.created_at, held.req.id.as_u64()));
        let mut still_held = Vec::new();
        for held in taken {
            if let Some(kept) = Self::write_held(store, &persist, held, release).await {
                still_held.push(kept);
            }
        }
        if still_held.is_empty() {
            return;
        }
        let mut s = store.write().await;
        s.held_for_dispatch
            .entry(session_id.to_string())
            .or_default()
            .extend(still_held);
    }

    async fn write_held(
        store: &Arc<RwLock<RequestStore>>,
        persist: &PersistHandle,
        held: HeldRequest,
        release: Release,
    ) -> Option<HeldRequest> {
        let policy = if release == Release::Everything || held.since.elapsed() >= HOLD_LIMIT {
            HeldPolicy::WriteNow
        } else {
            HeldPolicy::HoldForDispatch
        };
        persist.mark_held_for_dispatch(held.req.id, false);
        match capture_retry::record(persist.clone(), held.req.clone(), policy).await {
            Some(Recorded::HeldForDispatch | Recorded::HeldForPlacement(_)) => Some(held),
            Some(Recorded::Written(_)) => {
                store.write().await.remove_entry(&held.req.id);
                None
            }
            None => None,
        }
    }

    pub async fn write_held_requests_at_shutdown(store: &Arc<RwLock<RequestStore>>) {
        let (placing, sessions) = {
            let s = store.read().await;
            let placing: Vec<String> = s.held_for_placement.keys().cloned().collect();
            let sessions: Vec<String> = s.held_for_dispatch.keys().cloned().collect();
            (placing, sessions)
        };
        for session_id in placing {
            Self::release_placement_hold(store, &session_id, HeldPolicy::WriteNow).await;
        }
        for session_id in sessions {
            Self::release_held(store, &session_id, Release::Everything).await;
        }
    }

    pub async fn write_open_requests_at_shutdown(store: &Arc<RwLock<RequestStore>>) {
        Self::write_held_requests_at_shutdown(store).await;
        let open: Vec<_> = {
            let s = store.read().await;
            let Some(persist) = s.persist() else {
                return;
            };
            s.entries
                .values()
                .filter(|req| {
                    !req.status.is_terminal()
                        && matches!(
                            persist.request_row_state(req.id),
                            super::persistence::RowState::Pending
                        )
                })
                .map(|req| req.id)
                .collect()
        };
        for request_id in open {
            Self::close_aborted_request_in_db(
                store,
                request_id,
                super::persistence::request_lifecycle_close::AbortCause::ProxyShutdown,
            )
            .await;
        }
    }
}
