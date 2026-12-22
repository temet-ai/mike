use chrono::Utc;
use sqlx::PgPool;

use crate::session_state::actors::SessionView;
use crate::session_state::actors::calls::remember;
use crate::session_state::{KindRule, LaunchedFor, Lifecycle, SessionKind};
use crate::store::test_support::seed_session_turns;

#[derive(Debug, Clone, Copy)]
pub struct Seeded {
    pub id: i64,
    pub uuid: uuid::Uuid,
}

#[derive(Debug, Clone, Copy)]
pub struct SessionShape {
    pub kind: SessionKind,
    pub quiet: chrono::Duration,
    pub ended: bool,
    pub turns: i64,
}

impl SessionShape {
    pub fn live(kind: SessionKind) -> Self {
        Self {
            kind,
            quiet: chrono::Duration::minutes(30),
            ended: false,
            turns: 1,
        }
    }

    pub fn ended_days_ago(kind: SessionKind, days: i64) -> Self {
        Self {
            kind,
            quiet: chrono::Duration::days(days),
            ended: true,
            turns: 1,
        }
    }
}

pub async fn seed_shaped_session(
    pool: &PgPool,
    project: i64,
    shape: SessionShape,
) -> anyhow::Result<Seeded> {
    let uuid = uuid::Uuid::new_v4();
    let last_seen = Utc::now() - shape.quiet;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions
                (session_uuid, project_id, first_seen, last_seen, kind, kind_rule, ended_at,
                 ended_reason)
         VALUES ($1, $2, $3 - interval '1 hour', $3, $4, 'launch_plain',
                 CASE WHEN $5 THEN $3 END, CASE WHEN $5 THEN 'released' END)
         RETURNING id",
    )
    .bind(uuid)
    .bind(project)
    .bind(last_seen)
    .bind(shape.kind.as_str())
    .bind(shape.ended)
    .fetch_one(pool)
    .await?;
    if shape.turns > 0 {
        seed_session_turns(pool, &uuid.to_string(), project, shape.turns).await?;
    }
    Ok(Seeded { id, uuid })
}

pub fn view(session_id: i64, kind: SessionKind) -> SessionView {
    SessionView {
        session_id,
        session_uuid: None,
        kind: Some(kind),
        kind_rule: Some(KindRule::LaunchPlain),
        launcher: None,
        launched_for: LaunchedFor::default(),
        lifecycle: Lifecycle::Active,
        last_active_at: Some(Utc::now()),
        ended_at: None,
        calls_24h: 0,
    }
}

pub fn ended_view(session_id: i64, kind: SessionKind) -> SessionView {
    let at = Utc::now() - chrono::Duration::hours(1);
    SessionView {
        lifecycle: Lifecycle::Ended,
        last_active_at: Some(at),
        ended_at: Some(at),
        ..view(session_id, kind)
    }
}

pub fn remember_view(view: SessionView) {
    remember([view]);
}
