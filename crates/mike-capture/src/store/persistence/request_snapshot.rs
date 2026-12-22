use serde_json::Value as JsonValue;

use super::PersistError;
use super::capture_repo::CaptureDb;
use crate::store::models::InterceptedRequest;

pub(crate) struct TerminalResponseInsert<'a> {
    pub(crate) request_id: i64,
    pub(crate) response_status: i16,
    pub(crate) response_headers: &'a JsonValue,
    pub(crate) response_body: &'a [u8],
    pub(crate) upstream_request_id: Option<&'a str>,
    pub(crate) upstream_message_id: Option<&'a str>,
    pub(crate) token_usage: &'a JsonValue,
    pub(crate) stop_reason: Option<&'a str>,
    pub(crate) stop_details: Option<&'a JsonValue>,
    pub(crate) message_extras: Option<&'a JsonValue>,
    pub(crate) completed_at: Option<chrono::DateTime<chrono::Utc>>,
    pub(crate) stream_blocks_gapped: bool,
}

pub(crate) async fn insert_terminal_response_row(
    tx: &mut sqlx::PgConnection,
    row: &TerminalResponseInsert<'_>,
) -> Result<(), PersistError> {
    sqlx::query!(
        "INSERT INTO responses.responses (
            request_id,
            response_status, response_headers, response_body,
            upstream_request_id, upstream_message_id,
            token_usage, stop_reason_id, stop_details, completed_at,
            stream_blocks_gapped, message_extras
         )
         SELECT $1, $2, $3, $4, $5, $6, $7, sr.id, $9, $10, $11, $12
         FROM (SELECT $8::text AS code) AS v
         LEFT JOIN responses.stop_reasons sr ON sr.code = v.code
         WHERE NOT EXISTS (
             SELECT 1 FROM responses.responses WHERE request_id = $1
         )",
        row.request_id,
        row.response_status,
        row.response_headers,
        row.response_body,
        row.upstream_request_id,
        row.upstream_message_id,
        row.token_usage,
        row.stop_reason,
        row.stop_details,
        row.completed_at,
        row.stream_blocks_gapped,
        row.message_extras,
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

pub(crate) async fn insert_request_diagnostics(
    tx: &mut sqlx::PgConnection,
    request_db_id: i64,
    diagnostics: &JsonValue,
) -> Result<(), PersistError> {
    sqlx::query!(
        "INSERT INTO requests.diagnostics (
            request_id, category, analyzer, advice,
            matched_text, match_range, other_hits, created_at
         )
         SELECT $1,
                d->>'category', d->>'analyzer', d->>'advice',
                d->>'matched_text', d->'match_range',
                COALESCE(d->'other_hits', '[]'::jsonb),
                COALESCE((d->>'created_at')::timestamptz, NOW())
         FROM jsonb_array_elements($2::jsonb) d
         WHERE NOT EXISTS (
             SELECT 1 FROM requests.diagnostics WHERE request_id = $1
         )",
        request_db_id,
        diagnostics,
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

impl CaptureDb<'_> {
    pub(crate) async fn roll_session_summary_forward(
        &self,
        session_db_id: i64,
        req: &InterceptedRequest,
        status_str: &str,
        title: Option<&str>,
    ) {
        if let Err(e) = sqlx::query!(
            "UPDATE sessions.sessions
             SET last_seen   = GREATEST(last_seen, $2),
                 last_status = $3,
                 title       = COALESCE($4, title)
             WHERE id = $1
               AND (last_status IS DISTINCT FROM $3
                    OR last_seen < $2
                    OR title IS DISTINCT FROM COALESCE($4, title))",
            session_db_id,
            req.created_at,
            status_str,
            title,
        )
        .execute(&self.pool)
        .await
        {
            tracing::warn!(
                session_id = %req.session_id,
                error = %e,
                "post-commit sessions UPDATE failed — summary stale until next request"
            );
        }
    }
}
