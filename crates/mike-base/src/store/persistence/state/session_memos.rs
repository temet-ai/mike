use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use uuid::Uuid;

use super::super::{PersistError, PersistHandle};
use crate::held_blocks::BlockKey;
use crate::lesson_cache::{HeldRow, HeldTopicRow, RestoredHoldings};
use crate::state_store::{MemoKind, MemoRow, MemoSource, RowKey, RowValue, SessionRows};

type PrimeRow = (
    String,
    Option<String>,
    Option<String>,
    Option<serde_json::Value>,
    Option<DateTime<Utc>>,
    Option<i64>,
    Option<i32>,
    Option<String>,
    Option<String>,
    Option<DateTime<Utc>>,
);

type BootMemoRow = (
    Uuid,
    String,
    String,
    serde_json::Value,
    Option<DateTime<Utc>>,
);
type BootHeldRow = (
    Uuid,
    i64,
    i32,
    Option<String>,
    Option<String>,
    DateTime<Utc>,
);
type TopicRow = (Uuid, String, DateTime<Utc>);

const CURRENT_TOPICS: &str = r"SELECT s.session_uuid, i.topic, max(i.supplied_at)
       FROM sessions.sessions s
       JOIN memory.supplied_items i ON i.session_id = s.id
       LEFT JOIN LATERAL state.current_context(s.id) c ON true
      WHERE s.session_uuid = ANY($1)
        AND i.item_kind = 'topic'
        AND i.supplied_at >= coalesce(c.began_at, '-infinity'::timestamptz)
      GROUP BY s.session_uuid, i.topic";

#[derive(Debug, Default)]
pub struct BootMemos {
    pub rows: Vec<MemoRow>,
    pub primed: Vec<String>,
    pub held: RestoredHoldings,
}

impl MemoSource for PersistHandle {
    fn load_session(&self, session: Uuid) -> BoxFuture<'_, Result<SessionRows, PersistError>> {
        Box::pin(self.load_session_state(session))
    }
}

impl PersistHandle {
    pub async fn load_session_state(&self, session: Uuid) -> Result<SessionRows, PersistError> {
        crate::metrics::time_db("load_session_state", async move {
            let rows: Vec<PrimeRow> = sqlx::query_as(
                r"SELECT 'memo', kind, subkey, value, expires_at,
                         NULL::bigint, NULL::int, NULL::text, NULL::text, NULL::timestamptz
                    FROM state.session_memos
                   WHERE session_uuid = $1 AND kind <> 'verdict_deferred'
                     AND (expires_at IS NULL OR expires_at > now())
                  UNION ALL
                  SELECT 'held', NULL, NULL, NULL, NULL,
                         lesson_id, revision, block_source, block_sha256, held_at
                    FROM memory.lesson_holdings
                   WHERE session_uuid = $1",
            )
            .bind(session)
            .fetch_all(&self.pool)
            .await?;
            let topics: Vec<TopicRow> = sqlx::query_as(CURRENT_TOPICS)
                .bind([session].as_slice())
                .fetch_all(&self.pool)
                .await?;
            let session = session.to_string();
            let mut out = SessionRows::default();
            for row in rows {
                let (src, kind, subkey, value, expires_at, lesson_id, revision, source, sha, at) =
                    row;
                if src == "held" {
                    if let (Some(lesson_id), Some(revision), Some(at)) = (lesson_id, revision, at) {
                        let carrier = carrier_of(source, sha);
                        out.held.lessons.push(held_row(
                            &session,
                            (lesson_id, revision),
                            carrier,
                            at,
                        ));
                    }
                } else if let Some(row) = memo_row(&session, kind, subkey, value, expires_at) {
                    out.memos.push(row);
                }
            }
            out.held.topics = topic_rows(topics);
            Ok(out)
        })
        .await
    }

    pub async fn load_boot_memos(
        &self,
        since: DateTime<Utc>,
        replay_capacity: i64,
    ) -> Result<BootMemos, PersistError> {
        crate::metrics::time_db("load_boot_memos", async move {
            let sessions: Vec<(Uuid, bool)> = sqlx::query_as(
                r"WITH recent AS (
                      SELECT session_uuid FROM state.session_memos
                       WHERE updated_at >= $1 AND kind <> 'verdict_deferred'
                      UNION
                      SELECT session_uuid FROM memory.lesson_holdings WHERE held_at >= $1
                  ),
                  replays AS (
                      SELECT session_uuid, updated_at
                        FROM state.session_memos
                       WHERE kind = 'filter_replay'
                         AND (expires_at IS NULL OR expires_at > now())
                  ),
                  kept AS (
                      SELECT session_uuid FROM replays ORDER BY updated_at DESC LIMIT $2
                  )
                  SELECT r.session_uuid,
                         NOT EXISTS (SELECT 1 FROM replays p WHERE p.session_uuid = r.session_uuid)
                         OR EXISTS (SELECT 1 FROM kept k WHERE k.session_uuid = r.session_uuid)
                    FROM recent r",
            )
            .bind(since)
            .bind(replay_capacity)
            .fetch_all(&self.pool)
            .await?;
            let primed_uuids: Vec<Uuid> = sessions
                .iter()
                .filter(|(_, primable)| *primable)
                .map(|(uuid, _)| *uuid)
                .collect();
            let memos: Vec<BootMemoRow> = sqlx::query_as(
                r"SELECT session_uuid, kind, subkey, value, expires_at
                        FROM state.session_memos
                       WHERE kind <> 'verdict_deferred'
                         AND (expires_at IS NULL OR expires_at > now())
                         AND (session_uuid = ANY($1) OR kind = 'client_take')",
            )
            .bind(&primed_uuids)
            .fetch_all(&self.pool)
            .await?;
            let held: Vec<BootHeldRow> = sqlx::query_as(
                r"SELECT session_uuid, lesson_id, revision, block_source, block_sha256, held_at
                    FROM memory.lesson_holdings
                   WHERE session_uuid = ANY($1)",
            )
            .bind(&primed_uuids)
            .fetch_all(&self.pool)
            .await?;
            let topics: Vec<TopicRow> = sqlx::query_as(CURRENT_TOPICS)
                .bind(&primed_uuids)
                .fetch_all(&self.pool)
                .await?;
            Ok(BootMemos {
                rows: memos
                    .into_iter()
                    .filter_map(|(uuid, kind, subkey, value, expires_at)| {
                        memo_row(
                            &uuid.to_string(),
                            Some(kind),
                            Some(subkey),
                            Some(value),
                            expires_at,
                        )
                    })
                    .collect(),
                primed: primed_uuids.iter().map(Uuid::to_string).collect(),
                held: RestoredHoldings {
                    lessons: held
                        .into_iter()
                        .map(|(uuid, lesson_id, revision, source, sha, at)| {
                            let carrier = carrier_of(source, sha);
                            held_row(&uuid.to_string(), (lesson_id, revision), carrier, at)
                        })
                        .collect(),
                    topics: topic_rows(topics),
                },
            })
        })
        .await
    }

    pub(super) async fn write_session_memos(
        &self,
        rows: &[(RowKey, RowValue)],
    ) -> Result<(), PersistError> {
        let mut upsert = Upserts::default();
        let mut deletes: (Vec<Uuid>, Vec<&str>, Vec<&str>) = Default::default();
        for (key, value) in rows {
            let RowKey::SessionMemo {
                session,
                kind,
                subkey,
            } = key
            else {
                continue;
            };
            match value {
                RowValue::Json { value, expires_at } => {
                    upsert.sessions.push(*session);
                    upsert.kinds.push(kind.as_str());
                    upsert.subkeys.push(subkey);
                    upsert.values.push(value.clone());
                    upsert.expires.push(*expires_at);
                }
                _ => {
                    deletes.0.push(*session);
                    deletes.1.push(kind.as_str());
                    deletes.2.push(subkey);
                }
            }
        }
        crate::metrics::time_db("write_session_memos", async move {
            if !upsert.sessions.is_empty() {
                sqlx::query(
                    r"INSERT INTO state.session_memos
                          (session_uuid, kind, subkey, value, expires_at, updated_at)
                      SELECT s, k, sk, v, e, now()
                        FROM unnest($1::uuid[], $2::text[], $3::text[], $4::jsonb[], $5::timestamptz[])
                             AS u(s, k, sk, v, e)
                      ON CONFLICT (session_uuid, kind, subkey) DO UPDATE SET
                          value = EXCLUDED.value,
                          expires_at = EXCLUDED.expires_at,
                          updated_at = now()",
                )
                .bind(&upsert.sessions)
                .bind(&upsert.kinds)
                .bind(&upsert.subkeys)
                .bind(&upsert.values)
                .bind(&upsert.expires)
                .execute(&self.pool)
                .await?;
            }
            if !deletes.0.is_empty() {
                sqlx::query(
                    r"DELETE FROM state.session_memos m
                       USING unnest($1::uuid[], $2::text[], $3::text[]) AS d(s, k, sk)
                       WHERE m.session_uuid = d.s AND m.kind = d.k AND m.subkey = d.sk",
                )
                .bind(&deletes.0)
                .bind(&deletes.1)
                .bind(&deletes.2)
                .execute(&self.pool)
                .await?;
            }
            Ok(())
        })
        .await
    }

    pub async fn sweep_state_memos(&self, limit: i64) -> Result<u64, PersistError> {
        crate::metrics::time_db("sweep_state_memos", async move {
            let result = sqlx::query(
                r"WITH doomed AS (
                      SELECT m.ctid
                        FROM state.session_memos m
                       WHERE (m.expires_at IS NOT NULL AND m.expires_at < now() - interval '1 hour')
                          OR (m.updated_at < now() - interval '1 day'
                              AND NOT EXISTS (SELECT 1 FROM sessions.sessions s
                                               WHERE s.session_uuid = m.session_uuid))
                       LIMIT $1
                       FOR UPDATE SKIP LOCKED
                  )
                  DELETE FROM state.session_memos m USING doomed WHERE m.ctid = doomed.ctid",
            )
            .bind(limit)
            .execute(&self.pool)
            .await?;
            Ok(result.rows_affected())
        })
        .await
    }
}

#[derive(Default)]
struct Upserts<'a> {
    sessions: Vec<Uuid>,
    kinds: Vec<&'a str>,
    subkeys: Vec<&'a str>,
    values: Vec<serde_json::Value>,
    expires: Vec<Option<DateTime<Utc>>>,
}

fn memo_row(
    session: &str,
    kind: Option<String>,
    subkey: Option<String>,
    value: Option<serde_json::Value>,
    expires_at: Option<DateTime<Utc>>,
) -> Option<MemoRow> {
    Some(MemoRow {
        session: session.to_owned(),
        kind: MemoKind::parse(kind.as_deref()?)?,
        subkey: subkey?,
        value: value?,
        expires_at,
    })
}

fn held_row(
    session: &str,
    (lesson_id, revision): (i64, i32),
    carrier: Option<BlockKey>,
    held_at: DateTime<Utc>,
) -> HeldRow {
    HeldRow {
        session: session.to_owned(),
        lesson_id,
        revision,
        carrier,
        held_at,
    }
}

fn carrier_of(source: Option<String>, sha256: Option<String>) -> Option<BlockKey> {
    source
        .zip(sha256)
        .map(|(source, sha256)| BlockKey { source, sha256 })
}

fn topic_rows(rows: Vec<TopicRow>) -> Vec<HeldTopicRow> {
    rows.into_iter()
        .map(|(session, topic, held_at)| HeldTopicRow {
            session: session.to_string(),
            topic,
            held_at,
        })
        .collect()
}

#[cfg(test)]
#[path = "session_memos_load_tests.rs"]
mod session_memos_load_tests;
