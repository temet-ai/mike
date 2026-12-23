use std::collections::HashMap;

use serde_json::Value;
use sqlx::FromRow;

use super::{ResyncEngine, ResyncError};

pub const SENT_MESSAGES: &str = "requests.sent_messages";

const REQUESTS_PER_BATCH: i64 = 100;

#[derive(FromRow)]
struct SentMessage {
    request_id: i64,
    ord: i32,
    message_id: i64,
    cache_control: Option<Value>,
}

impl ResyncEngine {
    pub async fn replay_sent_messages(&self) -> Result<u64, ResyncError> {
        let requests = self.load_id_map("requests.requests").await?;
        let messages = self.load_id_map("messages.messages").await?;
        let mut total = 0;
        loop {
            let cursor = self.read_cursor(SENT_MESSAGES).await?;
            let rows = self.read_sent_messages(cursor).await?;
            let Some(last) = rows.last().map(|row| row.request_id) else {
                return Ok(total);
            };
            total += self
                .insert_sent_messages(rows, &requests, &messages)
                .await?;
            self.advance_cursor(SENT_MESSAGES, last).await?;
        }
    }

    pub async fn has_pending_sent_messages(&self) -> Result<bool, ResyncError> {
        let cursor = self.read_cursor(SENT_MESSAGES).await?;
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM requests.sent_messages WHERE request_id > $1)",
        )
        .bind(cursor)
        .fetch_one(&self.source)
        .await?)
    }

    async fn read_sent_messages(&self, cursor: i64) -> Result<Vec<SentMessage>, ResyncError> {
        Ok(sqlx::query_as(
            "SELECT s.request_id, s.ord, s.message_id, s.cache_control
               FROM requests.sent_messages s
              WHERE s.request_id IN (SELECT DISTINCT request_id
                                       FROM requests.sent_messages
                                      WHERE request_id > $1
                                      ORDER BY request_id
                                      LIMIT $2)
              ORDER BY s.request_id, s.ord",
        )
        .bind(cursor)
        .bind(REQUESTS_PER_BATCH)
        .fetch_all(&self.source)
        .await?)
    }

    async fn insert_sent_messages(
        &self,
        rows: Vec<SentMessage>,
        requests: &HashMap<i64, i64>,
        messages: &HashMap<i64, i64>,
    ) -> Result<u64, ResyncError> {
        let mut request_ids = Vec::with_capacity(rows.len());
        let mut ords = Vec::with_capacity(rows.len());
        let mut message_ids = Vec::with_capacity(rows.len());
        let mut cache_controls = Vec::with_capacity(rows.len());
        for row in rows {
            request_ids.push(remote_id(
                requests,
                "request_id",
                "requests.requests",
                row.request_id,
            )?);
            message_ids.push(remote_id(
                messages,
                "message_id",
                "messages.messages",
                row.message_id,
            )?);
            ords.push(row.ord);
            cache_controls.push(row.cache_control);
        }
        let inserted = sqlx::query(
            "INSERT INTO requests.sent_messages (request_id, ord, message_id, cache_control)
             SELECT * FROM unnest($1::bigint[], $2::integer[], $3::bigint[], $4::jsonb[])
             ON CONFLICT (request_id, ord) DO NOTHING",
        )
        .bind(&request_ids)
        .bind(&ords)
        .bind(&message_ids)
        .bind(&cache_controls)
        .execute(&self.dest)
        .await?;
        Ok(inserted.rows_affected())
    }
}

fn remote_id(
    map: &HashMap<i64, i64>,
    column: &str,
    references: &str,
    local_id: i64,
) -> Result<i64, ResyncError> {
    map.get(&local_id)
        .copied()
        .ok_or_else(|| ResyncError::UnmappedFk {
            table: SENT_MESSAGES.to_string(),
            column: column.to_string(),
            references: references.to_string(),
            local_id,
        })
}
