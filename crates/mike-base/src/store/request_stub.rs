use std::sync::Arc;

use tokio::sync::RwLock;

use super::RequestStore;
use super::models::{InterceptedRequest, RequestId, RequestStatus};
use super::persistence::request_lifecycle_close::AbortCause;
use super::persistence::{self, HeldPolicy, PersistHandle, RowState, capture_retry};

impl RequestStore {
    pub async fn capture_request_stub(
        store: &Arc<RwLock<RequestStore>>,
        req: &mut InterceptedRequest,
        is_new_session: bool,
    ) -> RequestId {
        let persist = {
            let s = store.read().await;
            req.thread = s.link_thread(req);
            match s.persist().cloned() {
                Some(handle) => handle,
                None => return req.id,
            }
        };
        Self::open_request(store, &persist, req, is_new_session).await
    }

    pub async fn insert_request_stub_to_db(
        store: &Arc<RwLock<RequestStore>>,
        req: &mut InterceptedRequest,
        is_new_session: bool,
    ) -> RequestId {
        let persist = {
            let s = store.read().await;
            match s.persist().cloned() {
                Some(handle) => handle,
                None => return req.id,
            }
        };
        Self::open_request(store, &persist, req, is_new_session).await
    }

    async fn open_request(
        store: &Arc<RwLock<RequestStore>>,
        persist: &PersistHandle,
        req: &mut InterceptedRequest,
        is_new_session: bool,
    ) -> RequestId {
        req.id = match persist.reserve_request_id().await {
            Ok(id) => RequestId::from_raw(id as u64),
            Err(error) => Self::id_reservation_failed(req, &error),
        };
        persist.hold_request_row(req.id);
        match Self::admit_session(persist, req, is_new_session).await {
            Ok(session_db_id) => {
                req.request_number =
                    Self::give_request_number(store, persist, &req.session_id, session_db_id).await;
            }
            Err(error) => tracing::warn!(
                request_id = %req.id,
                session_id = %req.session_id,
                error = %error,
                "the session of an arriving request could not be admitted; \
                 its write at completion admits it"
            ),
        }
        req.id
    }

    async fn admit_session(
        persist: &PersistHandle,
        req: &InterceptedRequest,
        is_new_session: bool,
    ) -> Result<i64, persistence::PersistError> {
        persist
            .request_writer()?
            .admit_capture_session(persist, req, is_new_session)
            .await
    }

    fn id_reservation_failed(
        req: &InterceptedRequest,
        error: &persistence::PersistError,
    ) -> RequestId {
        let fallback = RequestId::fallback();
        let reason = capture_retry::classify(error).reason().to_string();
        capture_retry::defer(fallback, req, &reason);
        tracing::warn!(
            request_id = %fallback,
            session_id = %req.session_id,
            reason,
            "no request id could be reserved; the request is kept and written when it completes"
        );
        fallback
    }

    async fn give_request_number(
        store: &Arc<RwLock<RequestStore>>,
        persist: &PersistHandle,
        session_id: &str,
        session_db_id: i64,
    ) -> Option<i64> {
        let seeded = {
            let s = store.read().await;
            s.session_meta
                .get(session_id)
                .and_then(|meta| meta.next_request_number)
        };
        let seed = match seeded {
            Some(next) => next,
            None => match persist.next_request_number(session_db_id).await {
                Ok(next) => next,
                Err(error) => {
                    tracing::warn!(
                        session_id,
                        error = %error,
                        "the session's next request number could not be read; \
                         the request is numbered when it is written"
                    );
                    return None;
                }
            },
        };
        let mut s = store.write().await;
        let meta = s.session_meta.entry(session_id.to_string()).or_default();
        meta.session_id = Some(session_db_id);
        let number = meta.next_request_number.unwrap_or(seed);
        meta.next_request_number = Some(number + 1);
        Some(number)
    }

    pub async fn close_aborted_request_in_db(
        store: &Arc<RwLock<RequestStore>>,
        request_id: RequestId,
        cause: AbortCause,
    ) {
        let taken = {
            let s = store.read().await;
            s.persist().cloned().zip(s.get(&request_id).cloned())
        };
        let Some((persist, mut req)) = taken else {
            return;
        };
        if !matches!(persist.request_row_state(request_id), RowState::Pending) {
            return;
        }
        persist.note_turn_embed_owed();
        req.status = RequestStatus::Error(cause.error_message().to_string());
        req.response_status = None;
        req.completed_at = req.completed_at.or_else(|| Some(chrono::Utc::now()));
        capture_retry::record(persist, req, HeldPolicy::WriteNow).await;
    }
}
