use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::super::{PersistError, PersistHandle};
use crate::state_store::{LinkRow, RowKey, RowValue, WindowRow};

type LinkTuple = (
    String,
    i32,
    Option<DateTime<Utc>>,
    bool,
    Option<DateTime<Utc>>,
    Option<i64>,
    Option<DateTime<Utc>>,
    Option<i64>,
    i32,
    Vec<DateTime<Utc>>,
    Option<serde_json::Value>,
);

impl PersistHandle {
    pub async fn load_llm_links(
        &self,
        machine: Uuid,
    ) -> Result<Vec<(String, LinkRow)>, PersistError> {
        crate::metrics::time_db("load_llm_links", async move {
            let rows: Vec<LinkTuple> = sqlx::query_as(
                r"SELECT link, failures, failing_since, announced, open_until, cooldown_ms,
                         hold_until, hold_wait_ms, timeout_streak, recent_calls, last_failure
                    FROM state.llm_links WHERE machine_uuid = $1",
            )
            .bind(machine)
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| {
                    (
                        r.0,
                        LinkRow {
                            failures: r.1,
                            failing_since: r.2,
                            announced: r.3,
                            open_until: r.4,
                            cooldown_ms: r.5,
                            hold_until: r.6,
                            hold_wait_ms: r.7,
                            timeout_streak: r.8,
                            recent_calls: r.9,
                            last_failure: r.10,
                        },
                    )
                })
                .collect())
        })
        .await
    }

    pub(super) async fn write_llm_links(
        &self,
        machine: Uuid,
        rows: &[(RowKey, RowValue)],
    ) -> Result<(), PersistError> {
        let mut links = Vec::new();
        let mut values = Vec::new();
        let mut deletes = Vec::new();
        for (key, value) in rows {
            let RowKey::LlmLink { link } = key else {
                continue;
            };
            match value {
                RowValue::Link(row) => {
                    links.push(link.as_str());
                    values.push(serde_json::to_value(row).unwrap_or_default());
                }
                _ => deletes.push(link.as_str()),
            }
        }
        crate::metrics::time_db("write_llm_links", async move {
            if !links.is_empty() {
                sqlx::query(
                    r"INSERT INTO state.llm_links
                          (machine_uuid, link, failures, failing_since, announced, open_until,
                           cooldown_ms, hold_until, hold_wait_ms, timeout_streak, recent_calls,
                           last_failure, updated_at)
                      SELECT $1, u.link, (u.v->>'failures')::int,
                             (u.v->>'failing_since')::timestamptz,
                             coalesce((u.v->>'announced')::boolean, false),
                             (u.v->>'open_until')::timestamptz, (u.v->>'cooldown_ms')::bigint,
                             (u.v->>'hold_until')::timestamptz, (u.v->>'hold_wait_ms')::bigint,
                             coalesce((u.v->>'timeout_streak')::int, 0),
                             coalesce(ARRAY(SELECT jsonb_array_elements_text(u.v->'recent_calls')::timestamptz),
                                      '{}'),
                             CASE WHEN jsonb_typeof(u.v->'last_failure') = 'null' THEN NULL
                                  ELSE u.v->'last_failure' END,
                             now()
                        FROM unnest($2::text[], $3::jsonb[]) AS u(link, v)
                      ON CONFLICT (machine_uuid, link) DO UPDATE SET
                          failures = EXCLUDED.failures, failing_since = EXCLUDED.failing_since,
                          announced = EXCLUDED.announced, open_until = EXCLUDED.open_until,
                          cooldown_ms = EXCLUDED.cooldown_ms, hold_until = EXCLUDED.hold_until,
                          hold_wait_ms = EXCLUDED.hold_wait_ms,
                          timeout_streak = EXCLUDED.timeout_streak,
                          recent_calls = EXCLUDED.recent_calls,
                          last_failure = EXCLUDED.last_failure, updated_at = now()",
                )
                .bind(machine)
                .bind(&links)
                .bind(&values)
                .execute(&self.pool)
                .await?;
            }
            if !deletes.is_empty() {
                sqlx::query("DELETE FROM state.llm_links WHERE machine_uuid = $1 AND link = ANY($2)")
                    .bind(machine)
                    .bind(&deletes)
                    .execute(&self.pool)
                    .await?;
            }
            Ok(())
        })
        .await
    }

    pub async fn load_limiter_windows(
        &self,
        machine: Uuid,
    ) -> Result<Vec<((String, String, String), WindowRow)>, PersistError> {
        crate::metrics::time_db("load_limiter_windows", async move {
            let rows: Vec<(String, String, String, i32, DateTime<Utc>)> = sqlx::query_as(
                r#"SELECT limiter, "window", role, used, window_start
                     FROM state.llm_limiter_windows WHERE machine_uuid = $1"#,
            )
            .bind(machine)
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|(limiter, window, role, used, window_start)| {
                    ((limiter, window, role), WindowRow { used, window_start })
                })
                .collect())
        })
        .await
    }

    pub(super) async fn write_limiter_windows(
        &self,
        machine: Uuid,
        rows: &[(RowKey, RowValue)],
    ) -> Result<(), PersistError> {
        let (mut limiters, mut windows, mut roles, mut used, mut starts) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (key, value) in rows {
            let (
                RowKey::LimiterWindow {
                    limiter,
                    window,
                    role,
                },
                RowValue::Window(row),
            ) = (key, value)
            else {
                continue;
            };
            limiters.push(limiter.as_str());
            windows.push(window.as_str());
            roles.push(role.as_str());
            used.push(row.used);
            starts.push(row.window_start);
        }
        if limiters.is_empty() {
            return Ok(());
        }
        crate::metrics::time_db("write_limiter_windows", async move {
            sqlx::query(
                r#"INSERT INTO state.llm_limiter_windows
                       (machine_uuid, limiter, "window", role, used, window_start, updated_at)
                   SELECT $1, l, w, r, u, s, now()
                     FROM unnest($2::text[], $3::text[], $4::text[], $5::int[], $6::timestamptz[])
                          AS x(l, w, r, u, s)
                   ON CONFLICT (machine_uuid, limiter, "window", role) DO UPDATE SET
                       used = EXCLUDED.used, window_start = EXCLUDED.window_start,
                       updated_at = now()"#,
            )
            .bind(machine)
            .bind(&limiters)
            .bind(&windows)
            .bind(&roles)
            .bind(&used)
            .bind(&starts)
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }
}
