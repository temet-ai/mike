use super::{PersistError, PersistHandle};
use crate::store::models::{RequestId, is_fallback};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbortCause {
    ClientCancelled,
    UpstreamFailed,
    StreamCutShort,
    ProxyShutdown,
}

impl AbortCause {
    pub fn error_message(self) -> &'static str {
        match self {
            AbortCause::ClientCancelled => "client cancelled",
            AbortCause::UpstreamFailed => "upstream failed before a response",
            AbortCause::StreamCutShort => "stream aborted",
            AbortCause::ProxyShutdown => "proxy shut down during the request",
        }
    }
}

pub(crate) async fn find_open_turn_for_session(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session_db_id: i64,
) -> Result<Option<i64>, PersistError> {
    let open_turn_id = sqlx::query_scalar!(
        "SELECT id FROM memory.operator_turns
          WHERE session_id = $1 AND closed_at IS NULL",
        session_db_id,
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(open_turn_id)
}

pub(crate) async fn close_open_turn_for_session(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session_db_id: i64,
) -> Result<Option<i64>, PersistError> {
    let aborted_turn_id: Option<i64> = sqlx::query_scalar!(
        "UPDATE memory.operator_turns t
     SET closed_at = NOW()
    WHERE t.session_id = $1
      AND t.closed_at  IS NULL
    RETURNING t.id",
        session_db_id,
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(aborted_turn_id)
}

impl PersistHandle {
    pub async fn mark_intercepted(&self, original_request_id: i64, correction_request_id: i64) {
        if is_fallback(original_request_id as u64) {
            tracing::warn!(
                original_request_id,
                "mark_intercepted skipped: the original request has no reserved id"
            );
            return;
        }
        let original = RequestId::from_raw(original_request_id as u64);
        let correction = (!is_fallback(correction_request_id as u64))
            .then(|| RequestId::from_raw(correction_request_id as u64));
        let waits = self.request_row_pending(original)
            || correction.is_some_and(|id| self.request_row_pending(id));
        if !waits {
            self.stamp_intercepted(
                original_request_id,
                correction.map(|_| correction_request_id),
            )
            .await;
            return;
        }
        let stamp_original = move |handle: PersistHandle, correction_row: Option<i64>| {
            handle.after_request_row(
                original,
                Box::new(move |handle, original_row| {
                    Box::pin(async move {
                        handle.stamp_intercepted(original_row, correction_row).await;
                    })
                }),
            );
        };
        match correction {
            Some(correction) => self.after_request_row(
                correction,
                Box::new(move |handle, correction_row| {
                    Box::pin(async move { stamp_original(handle, Some(correction_row)) })
                }),
            ),
            None => stamp_original(self.clone(), None),
        }
    }

    async fn stamp_intercepted(
        &self,
        original_request_id: i64,
        correction_request_id: Option<i64>,
    ) {
        let result = sqlx::query!(
            "UPDATE requests.requests
             SET intercepted                    = TRUE,
                 correction_request_id          = COALESCE($2, correction_request_id)
             WHERE id = $1
               AND (NOT intercepted
                    OR ($2::bigint IS NOT NULL AND correction_request_id IS DISTINCT FROM $2))",
            original_request_id,
            correction_request_id,
        )
        .execute(&self.pool)
        .await;
        if let Err(error) = result {
            tracing::warn!(
                original_request_id,
                correction_request_id,
                error = %error,
                "mark_intercepted DB update failed"
            );
        }
    }
}

#[cfg(test)]
#[path = "request_lifecycle_close_tests.rs"]
mod request_lifecycle_close_tests;
