use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::session_state::interjection::program_codes;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, Default)]
pub struct InterjectionFilter {
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
    pub launcher: Option<String>,
    pub issue: Option<String>,
    pub stage: Option<String>,
    pub role: Option<String>,
    pub kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct InterjectionRow {
    pub id: i64,
    pub session_id: Uuid,
    pub request_id: i64,
    pub operator_turn_id: Option<i64>,
    pub at: DateTime<Utc>,
    pub launcher: Option<String>,
    pub launched_for: Option<Value>,
    pub kind: Option<String>,
    pub first_kind: Option<String>,
    pub probability: Option<f32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct WeeklyInterjections {
    pub week: NaiveDate,
    pub launcher: String,
    pub stage: Option<String>,
    pub kind: String,
    pub count: i64,
    pub sessions: i64,
}

impl crate::store::persistence::dossier_repo::DossierDb<'_> {
    pub async fn list_interjections(
        self,
        filter: &InterjectionFilter,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<InterjectionRow>, PersistError> {
        crate::metrics::time_db("list_interjections", async move {
            Ok(sqlx::query_as(
                r#"SELECT i.id, s.session_uuid AS session_id, i.request_id, r.operator_turn_id,
                          i.created_at AS at, s.launcher, s.launched_for, i.kind, i.first_kind,
                          i.probability, i.text
                     FROM memory.interjection_kinds_v i
                     JOIN sessions.sessions s ON s.id = i.session_id
                     JOIN requests.requests r ON r.id = i.request_id
                    WHERE ($1::timestamptz IS NULL OR i.created_at >= $1)
                      AND ($2::timestamptz IS NULL OR i.created_at < $2)
                      AND ($3::text IS NULL OR s.launcher = $3)
                      AND ($4::text IS NULL OR split_part(s.launched_for ->> 'issue', '/', -1)
                                             = split_part($4, '/', -1))
                      AND ($5::text IS NULL OR s.launched_for ->> 'stage' = $5)
                      AND ($6::text IS NULL OR s.launched_for ->> 'role' = $6)
                      AND ($7::text IS NULL OR COALESCE(i.kind, 'unclassified') = $7)
                    ORDER BY i.created_at DESC, i.id DESC
                    LIMIT $8 OFFSET $9"#,
            )
            .bind(filter.since)
            .bind(filter.until)
            .bind(filter.launcher.as_deref())
            .bind(filter.issue.as_deref())
            .bind(filter.stage.as_deref())
            .bind(filter.role.as_deref())
            .bind(filter.kind.as_deref())
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn weekly_interjections(
        self,
        since: Option<DateTime<Utc>>,
        until: Option<DateTime<Utc>>,
        launcher: Option<&str>,
    ) -> Result<Vec<WeeklyInterjections>, PersistError> {
        crate::metrics::time_db("weekly_interjections", async move {
            Ok(sqlx::query_as(
                r#"WITH programs AS (
                       SELECT s.id, s.launcher, s.first_seen,
                              COALESCE(NULLIF(btrim(s.launched_for ->> 'role'), ''),
                                       NULLIF(btrim(s.launched_for ->> 'stage'), '')) AS stage
                         FROM sessions.sessions s
                        WHERE s.launcher = ANY($4)
                          AND ($3::text IS NULL OR s.launcher = $3)),
                   said AS (
                       SELECT date_trunc('week', i.created_at AT TIME ZONE 'UTC')::date AS week,
                              p.launcher, p.stage, COALESCE(i.kind, 'unclassified') AS kind,
                              count(*) AS n
                         FROM memory.interjection_kinds_v i
                         JOIN programs p ON p.id = i.session_id
                        WHERE ($1::timestamptz IS NULL OR i.created_at >= $1)
                          AND ($2::timestamptz IS NULL OR i.created_at < $2)
                        GROUP BY 1, 2, 3, 4),
                   started AS (
                       SELECT date_trunc('week', p.first_seen AT TIME ZONE 'UTC')::date AS week,
                              p.launcher, p.stage, count(*) AS n
                         FROM programs p
                        GROUP BY 1, 2, 3)
                   SELECT said.week, said.launcher, said.stage, said.kind, said.n AS count,
                          COALESCE(started.n, 0) AS sessions
                     FROM said
                     LEFT JOIN started ON started.week = said.week
                                      AND started.launcher = said.launcher
                                      AND started.stage IS NOT DISTINCT FROM said.stage
                    ORDER BY said.week DESC, said.launcher, said.stage NULLS LAST, said.kind"#,
            )
            .bind(since)
            .bind(until)
            .bind(launcher)
            .bind(program_codes())
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }
}
