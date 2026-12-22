use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct SessionFacts {
    pub id: i64,
    pub session_uuid: Uuid,
    pub kind: Option<String>,
    pub kind_rule: Option<String>,
    pub launcher: Option<String>,
    pub launcher_rule: Option<String>,
    pub launched_for: Option<serde_json::Value>,
    pub seat_role: Option<String>,
    pub client: Option<String>,
    pub client_version: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub context_window: Option<i64>,
    pub parent_session_id: Option<i64>,
    pub parent_session_uuid: Option<Uuid>,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct Place {
    pub machine_uuid: Option<Uuid>,
    pub machine_name: Option<String>,
    pub location_uuid: Option<Uuid>,
    pub root_path: Option<String>,
    pub project_id: Option<i64>,
    pub project_uuid: Option<Uuid>,
    pub project_resolution: Option<String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct ContextFacts {
    pub id: i64,
    pub began_at: DateTime<Utc>,
    pub cause: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct HeldBlock {
    pub source: String,
    pub carrier: String,
    pub blocks: i64,
    pub repeats: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct HeldLesson {
    pub lesson_id: i64,
    pub topic: Option<String>,
    pub revision: Option<i32>,
    pub route: String,
    pub held_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct Counted {
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct LastJudged {
    pub judge: String,
    pub at: DateTime<Utc>,
    pub operator_turn_id: Option<i64>,
}

const SESSION_SQL: &str = "SELECT s.id, s.session_uuid, s.kind, s.kind_rule, s.launcher,
        s.launcher_rule, s.launched_for, s.seat_role, s.client,
        s.client_version, s.model, s.permission_mode, s.context_window::bigint AS context_window,
        s.parent_session_id, p.session_uuid AS parent_session_uuid, s.first_seen, s.last_seen
   FROM sessions.sessions s
   LEFT JOIN sessions.sessions p ON p.id = s.parent_session_id
  WHERE ($1::bigint IS NOT NULL AND s.id = $1) OR ($2::uuid IS NOT NULL AND s.session_uuid = $2)";

pub(crate) async fn session(
    pool: &PgPool,
    id: Option<i64>,
    uuid: Option<Uuid>,
) -> sqlx::Result<Option<SessionFacts>> {
    sqlx::query_as(SESSION_SQL)
        .bind(id)
        .bind(uuid)
        .fetch_optional(pool)
        .await
}

pub(crate) async fn place(pool: &PgPool, session_id: i64) -> sqlx::Result<Option<Place>> {
    sqlx::query_as(
        "SELECT machine_uuid, machine_name, location_uuid, root_path, project_id, project_uuid,
                project_resolution
           FROM sessions.session_places WHERE session_id = $1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await
}

pub(crate) async fn ended_reason(pool: &PgPool, session_id: i64) -> sqlx::Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT ended_reason FROM sessions.session_lifecycle WHERE session_id = $1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await?
    .flatten())
}

pub(crate) async fn contexts(pool: &PgPool, session_id: i64) -> sqlx::Result<Vec<ContextFacts>> {
    sqlx::query_as(
        "SELECT id, began_at, cause FROM state.session_contexts
          WHERE session_id = $1 ORDER BY began_at DESC, id DESC",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await
}

pub(crate) async fn current_context(
    pool: &PgPool,
    session_id: i64,
) -> sqlx::Result<Option<ContextFacts>> {
    sqlx::query_as("SELECT id, began_at, cause FROM state.current_context($1)")
        .bind(session_id)
        .fetch_optional(pool)
        .await
}

pub(crate) async fn held_blocks(pool: &PgPool, session: Uuid) -> sqlx::Result<Vec<HeldBlock>> {
    sqlx::query_as(
        "WITH root AS (
           SELECT max(root_request_id) AS root FROM requests.injected_blocks WHERE session_uuid = $1
         )
         SELECT b.source, b.carrier, count(*) AS blocks,
                count(*) FILTER (WHERE b.repeat_of_request_id IS NOT NULL) AS repeats
           FROM requests.injected_blocks b, root
          WHERE b.session_uuid = $1 AND b.root_request_id = root.root
          GROUP BY b.source, b.carrier ORDER BY b.source, b.carrier",
    )
    .bind(session)
    .fetch_all(pool)
    .await
}

pub(crate) async fn held_lessons(pool: &PgPool, session: Uuid) -> sqlx::Result<Vec<HeldLesson>> {
    sqlx::query_as(
        "SELECT h.lesson_id, l.topic, h.revision, h.route, h.held_at
           FROM memory.lesson_holdings h
           LEFT JOIN memory.lessons l ON l.id = h.lesson_id
          WHERE h.session_uuid = $1 ORDER BY h.lesson_id",
    )
    .bind(session)
    .fetch_all(pool)
    .await
}

pub(crate) async fn client_stages(pool: &PgPool, session: Uuid) -> sqlx::Result<Vec<String>> {
    Ok(sqlx::query_scalar::<_, Vec<String>>(
        "SELECT stages FROM sessions.client_stages WHERE session_uuid = $1",
    )
    .bind(session)
    .fetch_optional(pool)
    .await?
    .unwrap_or_default())
}

pub(crate) async fn memo_kinds(pool: &PgPool, session: Uuid) -> sqlx::Result<Vec<Counted>> {
    sqlx::query_as(
        "SELECT kind AS name, count(*) AS count FROM state.session_memos
          WHERE session_uuid = $1 AND (expires_at IS NULL OR expires_at > now())
          GROUP BY kind ORDER BY kind",
    )
    .bind(session)
    .fetch_all(pool)
    .await
}

pub(crate) async fn lessons_decided_in_context(
    pool: &PgPool,
    session: Uuid,
    context_id: i64,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM state.session_memos
          WHERE session_uuid = $1 AND kind = 'lesson_decided' AND starts_with(subkey, $2)",
    )
    .bind(session)
    .bind(format!("{context_id}:"))
    .fetch_one(pool)
    .await
}

pub(crate) async fn calls_by_actor(pool: &PgPool, session_id: i64) -> sqlx::Result<Vec<Counted>> {
    sqlx::query_as(
        "SELECT coalesce(actor, role) AS name, count(*) AS count FROM llm.calls
          WHERE session_id = $1 AND created_at > now() - interval '24 hours'
            AND outcome NOT LIKE 'refused%'
          GROUP BY 1 ORDER BY 2 DESC, 1",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await
}

pub(crate) async fn last_judged(pool: &PgPool, session_id: i64) -> sqlx::Result<Vec<LastJudged>> {
    sqlx::query_as(
        "(SELECT 'turn_judge' AS judge, as_of AS at, operator_turn_id
            FROM memory.turn_verdicts WHERE session_id = $1 AND mode = 'live'
           ORDER BY as_of DESC LIMIT 1)
         UNION ALL
         (SELECT 'session_judge', judged_at, NULL::bigint
            FROM session_judges.verdicts WHERE session_id = $1 AND mode = 'live'
           ORDER BY judged_at DESC LIMIT 1)",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await
}

pub(crate) async fn steers_24h(pool: &PgPool, session_id: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM steering.interventions
          WHERE session_id = $1 AND created_at > now() - interval '24 hours'",
    )
    .bind(session_id)
    .fetch_one(pool)
    .await
}
