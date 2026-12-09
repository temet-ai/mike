use chrono::{DateTime, Duration, SubsecRound, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use super::test_rows::session;
use crate::session_state::contexts::{ClientCause, ClientEvent, ProxySighting, Reporter};
use crate::store::persistence::project_state::fixture::Fixture;

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct Row {
    cause: String,
    began_at: DateTime<Utc>,
    root: Option<i64>,
    client_reported_at: Option<DateTime<Utc>>,
}

fn base() -> DateTime<Utc> {
    (Utc::now() - Duration::hours(2)).trunc_subsecs(6)
}

fn at(base: DateTime<Utc>, minutes: i64, millis: i64) -> DateTime<Utc> {
    base + Duration::minutes(minutes) + Duration::milliseconds(millis)
}

async fn request(
    pool: &PgPool,
    session_id: i64,
    origin: &str,
    agent: Option<&str>,
    completed: Option<DateTime<Utc>>,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO requests.requests (
             session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
             status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id,
             created_at, completed_at, claude_code_agent_id)
         SELECT s.id, s.project_id, rm.id, '/v1/messages', false, 1, false, rs.id, '{}'::jsonb,
                '', '', rtt.id, rto.id, coalesce($3, now()), $3, $4
           FROM sessions.sessions s, requests.methods rm, requests.statuses rs,
                requests.turn_types rtt, requests.turn_origins rto
          WHERE s.id = $1 AND rm.code = 'POST' AND rs.code = 'complete'
            AND rtt.code = 'user_prompt' AND rto.code = $2
         RETURNING id",
    )
    .bind(session_id)
    .bind(origin)
    .bind(completed)
    .bind(agent)
    .fetch_one(pool)
    .await?)
}

fn sighting(summary: u8, root: i64, sighted: DateTime<Utc>) -> ProxySighting {
    ProxySighting {
        summary_sha256: [summary; 32],
        root_request_id: root,
        sighted_at: sighted,
    }
}

fn event(id: Uuid, when: DateTime<Utc>) -> ClientEvent {
    ClientEvent {
        event_id: id,
        at: when,
    }
}

async fn rows(pool: &PgPool, session_id: i64) -> anyhow::Result<Vec<Row>> {
    Ok(sqlx::query_as::<_, Row>(
        "SELECT cause, began_at, root_request_id AS root, client_reported_at
           FROM state.session_contexts
          WHERE session_id = $1 ORDER BY began_at, id",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await?)
}

struct Compaction {
    session_id: i64,
    root: i64,
    previous_done: DateTime<Utc>,
    sighted: DateTime<Utc>,
    reported: DateTime<Utc>,
}

async fn one_compaction(fx: &Fixture, b: DateTime<Utc>) -> anyhow::Result<Compaction> {
    let session_id = session(fx.handle.pool(), fx.sentinel, 0).await?;
    let previous_done = at(b, 0, 0);
    request(
        fx.handle.pool(),
        session_id,
        "primary",
        None,
        Some(previous_done),
    )
    .await?;
    let root = request(fx.handle.pool(), session_id, "primary", None, None).await?;
    Ok(Compaction {
        session_id,
        root,
        previous_done,
        sighted: at(b, 2, 0),
        reported: at(b, 1, 0),
    })
}

#[tokio::test]
async fn client_compaction_then_proxy_root_is_one_row() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let c = one_compaction(&fx, base()).await?;
    fx.handle
        .record_context_start(
            c.session_id,
            ClientCause::Compacted,
            Reporter::Tether,
            event(Uuid::new_v4(), c.reported),
        )
        .await?;
    fx.handle
        .record_proxy_compaction(c.session_id, sighting(1, c.root, c.sighted))
        .await?;
    let expected = vec![Row {
        cause: "compacted".into(),
        began_at: c.reported,
        root: Some(c.root),
        client_reported_at: Some(c.reported),
    }];
    assert_eq!(rows(fx.handle.pool(), c.session_id).await?, expected);
    fx.db.cleanup().await
}

#[tokio::test]
async fn proxy_root_then_client_compaction_is_one_row_marked_client() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let c = one_compaction(&fx, base()).await?;
    fx.handle
        .record_proxy_compaction(c.session_id, sighting(1, c.root, c.sighted))
        .await?;
    assert_eq!(
        rows(fx.handle.pool(), c.session_id).await?[0].began_at,
        c.previous_done
    );
    let current = fx
        .handle
        .record_context_start(
            c.session_id,
            ClientCause::Compacted,
            Reporter::Tether,
            event(Uuid::new_v4(), c.reported),
        )
        .await?;
    let expected = vec![Row {
        cause: "compacted".into(),
        began_at: c.reported,
        root: Some(c.root),
        client_reported_at: Some(c.reported),
    }];
    assert_eq!(rows(fx.handle.pool(), c.session_id).await?, expected);
    assert_eq!(current.map(|row| row.began_at), Some(c.reported));
    fx.db.cleanup().await
}

#[tokio::test]
async fn client_report_resent_with_same_event_id_is_noop() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let c = one_compaction(&fx, base()).await?;
    let resent = event(Uuid::new_v4(), c.reported);
    fx.handle
        .record_context_start(
            c.session_id,
            ClientCause::Compacted,
            Reporter::Tether,
            resent,
        )
        .await?;
    fx.handle
        .record_context_start(
            c.session_id,
            ClientCause::Compacted,
            Reporter::Tether,
            resent,
        )
        .await?;
    let reports: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM state.session_context_reports WHERE session_id = $1",
    )
    .bind(c.session_id)
    .fetch_one(fx.handle.pool())
    .await?;
    assert_eq!(reports, 1);
    assert_eq!(rows(fx.handle.pool(), c.session_id).await?.len(), 1);
    fx.db.cleanup().await
}

#[tokio::test]
async fn client_report_resent_an_hour_late_still_merges() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let c = one_compaction(&fx, base() - Duration::hours(1)).await?;
    fx.handle
        .record_proxy_compaction(c.session_id, sighting(1, c.root, c.sighted))
        .await?;
    fx.handle
        .record_context_start(
            c.session_id,
            ClientCause::Compacted,
            Reporter::Tether,
            event(Uuid::new_v4(), c.reported),
        )
        .await?;
    let found = rows(fx.handle.pool(), c.session_id).await?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].client_reported_at, Some(c.reported));
    fx.db.cleanup().await
}

#[tokio::test]
async fn same_summary_resend_starts_none() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let c = one_compaction(&fx, base()).await?;
    let resent = request(fx.handle.pool(), c.session_id, "primary", None, None).await?;
    fx.handle
        .record_proxy_compaction(c.session_id, sighting(1, c.root, c.sighted))
        .await?;
    fx.handle
        .record_proxy_compaction(c.session_id, sighting(1, resent, at(base(), 9, 0)))
        .await?;
    assert_eq!(rows(fx.handle.pool(), c.session_id).await?.len(), 1);
    fx.db.cleanup().await
}

#[path = "contexts_order_db_tests.rs"]
mod order;
