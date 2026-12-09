use chrono::{DateTime, Utc};
use sqlx::{PgConnection, Postgres, Transaction};

use crate::session_state::EndReason;
use crate::store::persistence::{PersistError, PersistHandle};

impl PersistHandle {
    pub async fn lock_sessions(
        connection: &mut PgConnection,
        session_ids: &[i64],
    ) -> Result<(), PersistError> {
        if session_ids.is_empty() {
            return Ok(());
        }
        sqlx::query_scalar!(
            "SELECT id FROM sessions.sessions WHERE id = ANY($1) ORDER BY id FOR UPDATE",
            session_ids,
        )
        .fetch_all(connection)
        .await?;
        Ok(())
    }

    pub async fn end_session(
        tx: &mut Transaction<'_, Postgres>,
        session_id: i64,
        reason: EndReason,
    ) -> Result<bool, PersistError> {
        let ended = Self::end_sessions(tx, &[(session_id, reason)]).await?;
        Ok(!ended.is_empty())
    }

    pub async fn end_sessions(
        tx: &mut Transaction<'_, Postgres>,
        ends: &[(i64, EndReason)],
    ) -> Result<Vec<i64>, PersistError> {
        end_guarded(tx, ends, None).await
    }

    pub async fn follow_runtime_lifecycle(
        tx: &mut Transaction<'_, Postgres>,
        session_id: i64,
    ) -> Result<bool, PersistError> {
        let lifecycle = sqlx::query_scalar!(
            "SELECT lifecycle FROM runtime.session_facts WHERE session_id = $1",
            session_id,
        )
        .fetch_optional(&mut **tx)
        .await?
        .flatten();
        match lifecycle.as_deref() {
            Some("ended" | "failed") => {
                Self::end_session(tx, session_id, EndReason::RuntimeEnded).await
            }
            Some(_) => reopen_runtime_end(tx, session_id).await,
            None => Ok(false),
        }
    }

    pub async fn end_session_by_uuid(
        tx: &mut Transaction<'_, Postgres>,
        session_uuid: uuid::Uuid,
        reason: EndReason,
    ) -> Result<bool, PersistError> {
        let session_id = sqlx::query_scalar!(
            "SELECT id FROM sessions.sessions WHERE session_uuid = $1",
            session_uuid,
        )
        .fetch_optional(&mut **tx)
        .await?;
        match session_id {
            Some(id) => Self::end_session(tx, id, reason).await,
            None => Ok(false),
        }
    }
}

async fn reopen_runtime_end(
    tx: &mut Transaction<'_, Postgres>,
    session_id: i64,
) -> Result<bool, PersistError> {
    let reopened = sqlx::query!(
        "UPDATE sessions.sessions
            SET ended_at = NULL, ended_reason = NULL
          WHERE id = $1
            AND ended_reason = 'runtime_ended'",
        session_id,
    )
    .execute(&mut **tx)
    .await?;
    Ok(reopened.rows_affected() > 0)
}

pub(crate) async fn end_guarded(
    tx: &mut Transaction<'_, Postgres>,
    ends: &[(i64, EndReason)],
    quiet_before: Option<DateTime<Utc>>,
) -> Result<Vec<i64>, PersistError> {
    let mut ids: Vec<i64> = Vec::with_capacity(ends.len());
    let mut reasons: Vec<String> = Vec::with_capacity(ends.len());
    for (id, reason) in ends {
        if !ids.contains(id) {
            ids.push(*id);
            reasons.push(reason.as_str().to_owned());
        }
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    PersistHandle::lock_sessions(tx, &ids).await?;
    let ended = sqlx::query_scalar!(
        "UPDATE sessions.sessions s
            SET ended_at = greatest(now(), l.last_active_at),
                ended_reason = e.reason
           FROM unnest($1::bigint[], $2::text[]) AS e(session_id, reason)
           JOIN sessions.session_lifecycle l ON l.session_id = e.session_id
          WHERE s.id = e.session_id
            AND l.ended_at IS NULL
            AND ($3::timestamptz IS NULL OR l.last_active_at < $3)
      RETURNING s.id",
        &ids,
        &reasons,
        quiet_before,
    )
    .fetch_all(&mut **tx)
    .await?;
    Ok(ended)
}
