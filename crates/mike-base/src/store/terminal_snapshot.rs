use std::sync::Arc;
use std::time::Instant;

use tokio::sync::{RwLock, broadcast};

use super::RequestStore;
use super::held_requests::Release;
use super::models::{InterceptedRequest, ProxyEvent, RequestId};
use super::operator_turns;
use super::persistence::{HeldPolicy, PersistHandle, Recorded, RecordedRow, capture_retry};
use crate::analysis::EmbeddingService;

pub(super) struct SnapshotContext {
    persist: PersistHandle,
    req: InterceptedRequest,
    embedding: Option<(EmbeddingService, Arc<tokio::sync::Semaphore>)>,
    turn_close_event_tx: Option<broadcast::Sender<ProxyEvent>>,
}

impl RequestStore {
    pub async fn snapshot_terminal(store: &Arc<RwLock<RequestStore>>, request_id: RequestId) {
        let Some(ctx) = Self::load_snapshot_context(store, request_id).await else {
            return;
        };
        if let Some(until) = Self::record_snapshot(store, &ctx, HeldPolicy::Hold).await {
            Self::hold_for_placement(store, ctx.req, until).await;
        }
    }

    pub async fn record_finished(store: &Arc<RwLock<RequestStore>>, req: InterceptedRequest) {
        if let Some(ctx) = Self::snapshot_context_for(store, req).await {
            Self::record_snapshot(store, &ctx, HeldPolicy::WriteNow).await;
        }
    }

    pub(super) async fn record_snapshot(
        store: &Arc<RwLock<RequestStore>>,
        ctx: &SnapshotContext,
        policy: HeldPolicy,
    ) -> Option<Instant> {
        let recorded = capture_retry::record(ctx.persist.clone(), ctx.req.clone(), policy).await;
        match recorded {
            Some(Recorded::Written(row)) => Self::after_written(store, ctx, ctx.req.id, row).await,
            Some(Recorded::HeldForDispatch) => {
                Self::hold_for_dispatch(store, ctx.req.clone()).await;
            }
            Some(Recorded::HeldForPlacement(until)) => return Some(until),
            None => {}
        }
        None
    }

    async fn after_written(
        store: &Arc<RwLock<RequestStore>>,
        ctx: &SnapshotContext,
        request_id: RequestId,
        row: RecordedRow,
    ) {
        {
            let mut s = store.write().await;
            if let Some(title) = row.title {
                s.set_session_title(&ctx.req.session_id, title);
            }
            s.remove_entry(&request_id);
        }
        Self::backfill_agent_instances(ctx, request_id).await;
        if !row.resolved_dispatch_ids.is_empty() {
            Self::release_held(store, &ctx.req.session_id, Release::Resolvable).await;
        }
        if let Some(turn_id) = row.closed_turn_id {
            Self::spawn_embed_for_closed_turn(ctx, turn_id);
            Self::notify_turn_closed(ctx, request_id, turn_id);
        }
    }

    async fn load_snapshot_context(
        store: &Arc<RwLock<RequestStore>>,
        request_id: RequestId,
    ) -> Option<SnapshotContext> {
        let req = {
            let s = store.read().await;
            s.get(&request_id).cloned()?
        };
        if !req.status.is_terminal() {
            return None;
        }
        Self::snapshot_context_for(store, req).await
    }

    pub(super) async fn snapshot_context_for(
        store: &Arc<RwLock<RequestStore>>,
        req: InterceptedRequest,
    ) -> Option<SnapshotContext> {
        let s = store.read().await;
        let persist = s.persist().cloned()?;
        let embedding = s.embedding().map(|(svc, sem)| (svc.clone(), sem.clone()));
        let turn_close_event_tx = s.analysis_wired().map(|(_, tx)| tx.clone());
        Some(SnapshotContext {
            persist,
            req,
            embedding,
            turn_close_event_tx,
        })
    }

    async fn backfill_agent_instances(ctx: &SnapshotContext, request_id: RequestId) {
        if (ctx.req.turn_origin == "primary" || ctx.req.turn_origin == "primary_first")
            && let Err(e) = ctx
                .persist
                .create_instances_for_dispatches(&ctx.req.session_id)
                .await
        {
            tracing::warn!(
                request_id = %request_id,
                session_id = %ctx.req.session_id,
                error = %e,
                "create_instances_for_dispatches failed — agent attribution skipped"
            );
        }
    }

    fn spawn_embed_for_closed_turn(ctx: &SnapshotContext, turn_id: i64) {
        let Some((service, permits)) = ctx.embedding.clone() else {
            ctx.persist.note_turn_embed_owed();
            return;
        };
        if !service.is_available() {
            ctx.persist.note_turn_embed_owed();
            return;
        }
        match permits.try_acquire_owned() {
            Ok(permit) => {
                let persist_for_embed = ctx.persist.clone();
                crate::observability::spans::spawn_detached(async move {
                    let _permit = permit;
                    if let Err(e) =
                        operator_turns::embed_turn(&persist_for_embed, &service, turn_id).await
                    {
                        tracing::warn!(
                            turn_id,
                            error = %e,
                            "best-effort turn embedding failed; backfill will pick up"
                        );
                    }
                });
            }
            Err(_) => {
                ctx.persist.note_turn_embed_owed();
                tracing::debug!(
                    session_id = %ctx.req.session_id,
                    turn_id,
                    "embedding semaphore saturated — turn left for periodic backfill"
                );
            }
        }
    }

    fn notify_turn_closed(ctx: &SnapshotContext, request_id: RequestId, turn_id: i64) {
        let Some(tx) = ctx.turn_close_event_tx.as_ref() else {
            return;
        };
        let _ = tx.send(ProxyEvent::OperatorTurnClosed {
            closed_turn_id: turn_id,
            session_id: ctx.req.session_id.clone(),
            new_request_id: request_id,
            human_prompt: ctx.req.human_prompt.clone(),
        });
    }
}

#[cfg(test)]
#[path = "terminal_snapshot_tests.rs"]
mod tests;
