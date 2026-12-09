use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{PersistError, PersistHandle};
use crate::held_blocks::{BlockKey, Delivered, RequestRef};

pub struct HeldRows {
    pub root: u64,
    pub held: Vec<(BlockKey, u64)>,
}

impl PersistHandle {
    pub async fn record_injected_blocks(
        &self,
        session_uuid: Uuid,
        request_id: u64,
        root: u64,
        delivered: &[Delivered],
    ) -> Result<(), PersistError> {
        if delivered.is_empty() {
            return Ok(());
        }
        let sources: Vec<&str> = delivered.iter().map(|d| d.key.source.as_str()).collect();
        let shas: Vec<&str> = delivered.iter().map(|d| d.key.sha256.as_str()).collect();
        let carriers: Vec<&str> = delivered.iter().map(|d| d.carrier.as_str()).collect();
        let repeats: Vec<Option<i64>> = delivered
            .iter()
            .map(|d| d.repeat_of.and_then(RequestRef::captured).map(as_db_id))
            .collect();
        crate::metrics::time_db("record_injected_blocks", async move {
            sqlx::query(
                r"INSERT INTO requests.injected_blocks
                      (session_uuid, request_id, root_request_id, source, content_sha256,
                       carrier, repeat_of_request_id)
                  SELECT $1, $2, $3, b.source, b.sha, b.carrier, b.repeat_of
                    FROM unnest($4::text[], $5::text[], $6::text[], $7::bigint[])
                         AS b(source, sha, carrier, repeat_of)",
            )
            .bind(session_uuid)
            .bind(as_db_id(request_id))
            .bind(as_db_id(root))
            .bind(&sources)
            .bind(&shas)
            .bind(&carriers)
            .bind(&repeats)
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }

    pub async fn load_held_blocks(&self, session: &str) -> Result<bool, PersistError> {
        if crate::held_blocks::knows(session) {
            return Ok(true);
        }
        let Ok(session_uuid) = session.parse::<Uuid>() else {
            return Ok(false);
        };
        let Some(rows) = self.latest_held_blocks(session_uuid).await? else {
            return Ok(false);
        };
        crate::held_blocks::restore(session, rows.root, rows.held);
        Ok(true)
    }

    pub async fn latest_held_blocks(
        &self,
        session_uuid: Uuid,
    ) -> Result<Option<HeldRows>, PersistError> {
        crate::metrics::time_db("latest_held_blocks", async move {
            let rows: Vec<(i64, String, String, i64)> = sqlx::query_as(
                r"WITH latest AS (
                      SELECT max(root_request_id) AS root
                        FROM requests.injected_blocks
                       WHERE session_uuid = $1
                  )
                  SELECT b.root_request_id, b.source, b.content_sha256, min(b.request_id)
                    FROM requests.injected_blocks b
                    JOIN latest l ON b.root_request_id = l.root
                   WHERE b.session_uuid = $1
                   GROUP BY b.root_request_id, b.source, b.content_sha256",
            )
            .bind(session_uuid)
            .fetch_all(&self.pool)
            .await?;
            let Some(root) = rows.first().map(|row| row.0) else {
                return Ok(None);
            };
            Ok(Some(HeldRows {
                root: from_db_id(root),
                held: rows
                    .into_iter()
                    .map(|(_, source, sha256, first)| {
                        (BlockKey { source, sha256 }, from_db_id(first))
                    })
                    .collect(),
            }))
        })
        .await
    }
}

const RECENT_HELD_SQL: &str = r"WITH recent AS (
      SELECT DISTINCT session_uuid
        FROM requests.injected_blocks
       WHERE seen_at >= $1
  ), roots AS (
      SELECT b.session_uuid, max(b.root_request_id) AS root
        FROM requests.injected_blocks b
        JOIN recent r ON r.session_uuid = b.session_uuid
       GROUP BY b.session_uuid
  )
  SELECT b.session_uuid, b.root_request_id, b.source, b.content_sha256, min(b.request_id)
    FROM requests.injected_blocks b
    JOIN roots r ON r.session_uuid = b.session_uuid AND r.root = b.root_request_id
   WHERE b.carrier <> 'missed'
   GROUP BY b.session_uuid, b.root_request_id, b.source, b.content_sha256
   ORDER BY b.session_uuid";

impl PersistHandle {
    pub async fn recent_held_blocks(
        &self,
        since: DateTime<Utc>,
    ) -> Result<Vec<(Uuid, HeldRows)>, PersistError> {
        crate::metrics::time_db("recent_held_blocks", async move {
            let rows: Vec<(Uuid, i64, String, String, i64)> = sqlx::query_as(RECENT_HELD_SQL)
                .bind(since)
                .fetch_all(&self.pool)
                .await?;
            Ok(group_by_session(rows))
        })
        .await
    }
}

fn group_by_session(rows: Vec<(Uuid, i64, String, String, i64)>) -> Vec<(Uuid, HeldRows)> {
    let mut sessions: Vec<(Uuid, HeldRows)> = Vec::new();
    for (session, root, source, sha256, first) in rows {
        let key = BlockKey { source, sha256 };
        match sessions.last_mut() {
            Some((last, rows)) if *last == session => rows.held.push((key, from_db_id(first))),
            _ => sessions.push((
                session,
                HeldRows {
                    root: from_db_id(root),
                    held: vec![(key, from_db_id(first))],
                },
            )),
        }
    }
    sessions
}

fn as_db_id(id: u64) -> i64 {
    i64::try_from(id).unwrap_or(i64::MAX)
}

fn from_db_id(id: i64) -> u64 {
    u64::try_from(id).unwrap_or_default()
}

#[cfg(test)]
#[path = "held_blocks_db_tests.rs"]
mod held_blocks_db_tests;
