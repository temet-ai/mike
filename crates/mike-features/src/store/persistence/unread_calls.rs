use chrono::{DateTime, Utc};

use super::PersistError;
use super::turn_tool_call_reads::TurnToolCallMetaRow;
use crate::steerer::fleet::assessment::reading::Unread;
use crate::steerer::verifier::trajectory_digest::detail_from;

#[derive(Debug, Clone, Copy)]
pub struct JudgedRequest {
    pub id: i64,
    pub completed_at: DateTime<Utc>,
    pub first_request: i64,
    pub first_at: DateTime<Utc>,
}

pub struct UnreadWindow<'a> {
    pub session_id: i64,
    pub judged: (i64, DateTime<Utc>),
    pub from_request: i64,
    pub seen_at: DateTime<Utc>,
    pub read: &'a [i64],
    pub later: &'a [i64],
    pub due: &'a [i64],
}

impl crate::store::persistence::steerer_repo::SteererDb<'_> {
    pub async fn fetch_judged_request(
        self,
        request_id: i64,
        session_id: i64,
        turn_id: Option<i64>,
    ) -> Result<Option<JudgedRequest>, PersistError> {
        crate::metrics::time_db("fetch_judged_request", async {
            let row = sqlx::query_file!(
                "src/store/persistence/turn_tool_call_reads/judged.sql",
                request_id,
                session_id,
                turn_id,
            )
            .fetch_optional(&self.pool)
            .await?;
            Ok(row.map(|row| JudgedRequest {
                id: request_id,
                completed_at: row.completed_at,
                first_request: row.first_request,
                first_at: row.first_at,
            }))
        })
        .await
    }

    pub async fn fetch_read_calls(
        self,
        work_id: i64,
        seen_at: DateTime<Utc>,
        through_version: i32,
    ) -> Result<Vec<i64>, PersistError> {
        crate::metrics::time_db("fetch_read_calls", async {
            Ok(sqlx::query_scalar!(
                r#"SELECT unnest(read_calls) AS "id!" FROM state.actor_checkpoints
                    WHERE work_id = $1 AND created_at > $2::timestamptz - interval '2 hours'
                      AND version <= $3"#,
                work_id,
                seen_at,
                through_version
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn fetch_unread_calls(
        self,
        window: &UnreadWindow<'_>,
    ) -> Result<Vec<Unread>, PersistError> {
        crate::metrics::time_db("fetch_unread_calls", async {
            let rows = sqlx::query_file!(
                "src/store/persistence/turn_tool_call_reads/unread.sql",
                window.session_id,
                window.judged.0,
                window.judged.1,
                window.from_request,
                window.seen_at,
                window.read,
                window.later,
                window.due,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|row| Unread {
                    id: row.id,
                    detail: detail_from(row.target.as_deref(), row.result_head.as_deref()),
                    call: TurnToolCallMetaRow {
                        tool_id: row.tool_id,
                        tool_name: row.tool_name,
                        input_bytes: row.input_bytes,
                        ord: row.ord,
                        request_id: row.request_id,
                        has_result: row.has_result,
                        result_is_error: row.result_is_error,
                        result_content_bytes: row.result_content_bytes,
                        operation: row.operation,
                    },
                })
                .collect())
        })
        .await
    }
}
