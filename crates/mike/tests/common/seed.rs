#![allow(dead_code)]

use chrono::{DateTime, Utc};
use sqlx::PgPool;

pub async fn database_now(pool: &PgPool) -> anyhow::Result<DateTime<Utc>> {
    Ok(sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(pool)
        .await?)
}

pub async fn seed_project(pool: &PgPool, project_path: &str) -> anyhow::Result<i64> {
    mike::store::test_support::seed_project_once(pool, project_path).await
}

pub async fn seed_location(
    pool: &PgPool,
    project_id: i64,
    machine: uuid::Uuid,
    root: &str,
) -> anyhow::Result<uuid::Uuid> {
    sqlx::query(
        "INSERT INTO projects.machines (machine_uuid, name) VALUES ($1, 'test-host-' || $1::uuid::text)
         ON CONFLICT DO NOTHING",
    )
    .bind(machine)
    .execute(pool)
    .await?;
    Ok(sqlx::query_scalar(
        "INSERT INTO projects.locations (project_id, machine_uuid, root_path, replacement_done_at)
         VALUES ($1, $2, $3, now()) RETURNING location_uuid",
    )
    .bind(project_id)
    .bind(machine)
    .bind(root)
    .fetch_one(pool)
    .await?)
}

pub async fn seed_host_location(pool: &PgPool, label: &str) -> anyhow::Result<(String, i64)> {
    let root = format!("/srv/{label}-{}", uuid::Uuid::new_v4());
    let project = seed_host_location_at(pool, &root).await?;
    Ok((root, project))
}

pub async fn seed_host_location_at(pool: &PgPool, root: &str) -> anyhow::Result<i64> {
    let machine = mike::machine_identity::load_default().await?.machine_uuid;
    let project = seed_project(pool, root).await?;
    seed_location(pool, project, machine, root).await?;
    Ok(project)
}

pub async fn seed_session(pool: &PgPool, project_id: i64, session_id: &str) -> anyhow::Result<()> {
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO sessions.sessions
            (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1::text::uuid, $2, $3, $3)
         ON CONFLICT (session_uuid) DO NOTHING",
    )
    .bind(session_id)
    .bind(project_id)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

enum SessionRef<'a> {
    Pk(i64),
    Uuid { uuid: &'a str, ensure: bool },
}

pub struct SeedRequest<'a> {
    id: i64,
    project_id: i64,
    session: Option<SessionRef<'a>>,
    turn_origin: &'a str,
    status: &'a str,
    turn_type: &'a str,
    subagent_persona: Option<&'a str>,
    created_at: DateTime<Utc>,
}

impl<'a> SeedRequest<'a> {
    pub fn new(id: i64, project_id: i64) -> Self {
        Self {
            id,
            project_id,
            session: None,
            turn_origin: "primary",
            status: "complete",
            turn_type: "user_prompt",
            subagent_persona: None,
            created_at: Utc::now(),
        }
    }

    pub fn session_pk(mut self, pk: i64) -> Self {
        self.session = Some(SessionRef::Pk(pk));
        self
    }

    pub fn session_uuid(mut self, uuid: &'a str) -> Self {
        self.session = Some(SessionRef::Uuid {
            uuid,
            ensure: false,
        });
        self
    }

    pub fn session_uuid_ensure(mut self, uuid: &'a str) -> Self {
        self.session = Some(SessionRef::Uuid { uuid, ensure: true });
        self
    }

    pub fn turn_origin(mut self, origin: &'a str) -> Self {
        self.turn_origin = origin;
        self
    }

    pub fn status(mut self, status: &'a str) -> Self {
        self.status = status;
        self
    }

    pub fn turn_type(mut self, turn_type: &'a str) -> Self {
        self.turn_type = turn_type;
        self
    }

    pub fn subagent_persona(mut self, persona: Option<&'a str>) -> Self {
        self.subagent_persona = persona;
        self
    }

    pub fn created_at(mut self, created_at: DateTime<Utc>) -> Self {
        self.created_at = created_at;
        self
    }

    pub async fn insert(self, pool: &PgPool) -> anyhow::Result<i64> {
        let session = self
            .session
            .ok_or_else(|| anyhow::anyhow!("SeedRequest: session ref not set"))?;

        match session {
            SessionRef::Pk(pk) => {
                sqlx::query(
                    "INSERT INTO requests.requests (
                        id, session_id, project_id, method_id, path, is_streaming,
                        message_count, is_tool_loop, status_id, params,
                        last_user_message, human_prompt, turn_type_id,
                        turn_origin_id, subagent_persona, created_at
                     )
                     OVERRIDING SYSTEM VALUE
                     SELECT $1, $2, $3, rm.id, '/v1/messages', false,
                            0, false, rs.id, '{}'::jsonb,
                            '', '', rtt.id,
                            rto.id, $4, $5
                     FROM requests.methods rm, requests.statuses rs,
                          requests.turn_types rtt, requests.turn_origins rto
                     WHERE rm.code = 'POST' AND rs.code = $6
                       AND rtt.code = $7 AND rto.code = $8",
                )
                .bind(self.id)
                .bind(pk)
                .bind(self.project_id)
                .bind(self.subagent_persona)
                .bind(self.created_at)
                .bind(self.status)
                .bind(self.turn_type)
                .bind(self.turn_origin)
                .execute(pool)
                .await?;
            }
            SessionRef::Uuid { uuid, ensure } => {
                if ensure {
                    sqlx::query(
                        "INSERT INTO sessions.sessions
                            (session_uuid, project_id, first_seen, last_seen)
                         VALUES ($1::text::uuid, $2, $3, $3)
                         ON CONFLICT (session_uuid) DO NOTHING",
                    )
                    .bind(uuid)
                    .bind(self.project_id)
                    .bind(self.created_at)
                    .execute(pool)
                    .await?;
                }
                let session_uuid: uuid::Uuid = uuid.parse()?;
                sqlx::query(
                    "INSERT INTO requests.requests (
                        id, session_id, project_id, method_id, path, is_streaming,
                        message_count, is_tool_loop, status_id, params,
                        last_user_message, human_prompt, turn_type_id,
                        turn_origin_id, subagent_persona, created_at
                     )
                     OVERRIDING SYSTEM VALUE
                     SELECT $1,
                            (SELECT id FROM sessions.sessions WHERE session_uuid = $2),
                            $3, rm.id, '/v1/messages', false,
                            0, false, rs.id, '{}'::jsonb,
                            '', '', rtt.id,
                            rto.id, $4, $5
                     FROM requests.methods rm, requests.statuses rs,
                          requests.turn_types rtt, requests.turn_origins rto
                     WHERE rm.code = 'POST' AND rs.code = $6
                       AND rtt.code = $7 AND rto.code = $8",
                )
                .bind(self.id)
                .bind(session_uuid)
                .bind(self.project_id)
                .bind(self.subagent_persona)
                .bind(self.created_at)
                .bind(self.status)
                .bind(self.turn_type)
                .bind(self.turn_origin)
                .execute(pool)
                .await?;
            }
        }
        Ok(self.id)
    }
}

const CLOSED_TOO_LONG_AGO_TO_QUEUE_WORK: i32 = 31;

pub async fn seed_long_closed_turns(
    pool: &PgPool,
    session_uuid: &str,
    count: i64,
) -> anyhow::Result<()> {
    let seeded = sqlx::query(
        "WITH request AS (
            INSERT INTO requests.requests (
                session_id, project_id, method_id, path, is_streaming, message_count,
                is_tool_loop, status_id, params, last_user_message, human_prompt,
                turn_type_id, turn_origin_id, created_at, completed_at)
            SELECT s.id, s.project_id, rm.id, '/v1/messages', false, 0,
                   false, rs.id, '{}'::jsonb, '', '',
                   rtt.id, rto.id, at.time, at.time
              FROM generate_series(1::bigint, $2) AS g(i)
             CROSS JOIN LATERAL (
                SELECT now() - make_interval(days => $3) + g.i * interval '1 microsecond' AS time
             ) at
             CROSS JOIN sessions.sessions s
             CROSS JOIN requests.methods rm
             CROSS JOIN requests.statuses rs
             CROSS JOIN requests.turn_types rtt
             CROSS JOIN requests.turn_origins rto
             WHERE s.session_uuid = $1::text::uuid
               AND rm.code = 'POST' AND rs.code = 'complete'
               AND rtt.code = 'user_prompt' AND rto.code = 'primary'
             ORDER BY g.i
            RETURNING id, session_id, project_id, created_at)
         INSERT INTO memory.operator_turns (
            session_id, project_id, start_request_id, end_request_id,
            outcome_id, classified_at, closed_at, created_at)
         SELECT r.session_id, r.project_id, r.id, r.id, o.id, r.created_at, r.created_at,
                r.created_at
           FROM request r
          CROSS JOIN memory.turn_outcomes o
          WHERE o.code = 'unknown'",
    )
    .bind(session_uuid)
    .bind(count)
    .bind(CLOSED_TOO_LONG_AGO_TO_QUEUE_WORK)
    .execute(pool)
    .await?;
    anyhow::ensure!(
        seeded.rows_affected() == count as u64,
        "every turn is seeded"
    );
    Ok(())
}
