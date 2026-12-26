use chrono::{DateTime, Duration, SubsecRound, Utc};
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::session_state::contexts::ProxySighting;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};

pub(super) struct Served {
    pub db: TestDbHandle,
    pub persist: PersistHandle,
    pub base: String,
}

pub(super) async fn serve() -> anyhow::Result<Option<Served>> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(None);
    };
    let persist = db.persist().await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let router = crate::app::inspect_router_on(state, listener.local_addr()?);
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok(Some(Served { db, persist, base }))
}

async fn report(base: &str, session: Uuid, events: Value) -> anyhow::Result<Value> {
    let response = reqwest::Client::new()
        .post(format!("{base}/api/sessions/{session}/client-report"))
        .json(&json!({ "events": events }))
        .send()
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    Ok(response.json().await?)
}

fn started(source: &str, continues: Option<Uuid>, mode: Option<&str>) -> Value {
    json!({
        "event_id": Uuid::new_v4(),
        "at_ms": Utc::now().timestamp_millis(),
        "kind": "started",
        "source": source,
        "continues": continues,
        "permission_mode": mode,
    })
}

fn context_event(kind: &str, event_id: Uuid, at: DateTime<Utc>) -> Value {
    json!({ "event_id": event_id, "at_ms": at.timestamp_millis(), "kind": kind })
}

#[derive(Debug, sqlx::FromRow)]
struct SessionRow {
    id: i64,
    parent_session_id: Option<i64>,
    parent_via: Option<String>,
    permission_mode: Option<String>,
}

async fn session_row(pool: &PgPool, session: Uuid) -> anyhow::Result<SessionRow> {
    Ok(sqlx::query_as::<_, SessionRow>(
        "SELECT id, parent_session_id, parent_via, permission_mode
           FROM sessions.sessions WHERE session_uuid = $1",
    )
    .bind(session)
    .fetch_one(pool)
    .await?)
}

async fn causes(pool: &PgPool, session_id: i64) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT cause FROM state.session_contexts WHERE session_id = $1 ORDER BY began_at, id",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await?)
}

async fn parent(served: &Served) -> anyhow::Result<(Uuid, i64)> {
    let parent = Uuid::new_v4();
    report(
        &served.base,
        parent,
        json!([started("startup", None, None)]),
    )
    .await?;
    Ok((parent, session_row(served.persist.pool(), parent).await?.id))
}

async fn continued_by(source: &str) -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let (parent_uuid, parent_id) = parent(&served).await?;
    let child = Uuid::new_v4();
    let answer = report(
        &served.base,
        child,
        json!([started(source, Some(parent_uuid), None)]),
    )
    .await?;
    assert_eq!(answer["failed"], json!([]));
    let row = session_row(served.persist.pool(), child).await?;
    assert_eq!(row.parent_session_id, Some(parent_id));
    assert_eq!(row.parent_via.as_deref(), Some(source));
    assert_eq!(causes(served.persist.pool(), row.id).await?, vec!["first"]);
    served.db.cleanup().await
}

#[tokio::test]
async fn client_report_started_new_stores_nothing() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let session = Uuid::new_v4();
    report(
        &served.base,
        session,
        json!([started("startup", None, None)]),
    )
    .await?;
    report(
        &served.base,
        session,
        json!([started("startup", None, None)]),
    )
    .await?;
    let row = session_row(served.persist.pool(), session).await?;
    assert_eq!(row.parent_session_id, None);
    assert_eq!(row.parent_via, None);
    assert_eq!(causes(served.persist.pool(), row.id).await?, vec!["first"]);
    served.db.cleanup().await
}

#[tokio::test]
async fn client_report_started_resume_links_parent() -> anyhow::Result<()> {
    continued_by("resume").await
}

#[tokio::test]
async fn client_report_started_fork_links_parent() -> anyhow::Result<()> {
    continued_by("fork").await
}

#[tokio::test]
async fn client_report_started_clear_links_parent_and_context() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let (parent_uuid, parent_id) = parent(&served).await?;
    let child = Uuid::new_v4();
    let at = Utc::now() + Duration::seconds(5);
    report(
        &served.base,
        child,
        json!([
            started("clear", Some(parent_uuid), None),
            context_event("cleared", Uuid::new_v4(), at),
        ]),
    )
    .await?;
    let row = session_row(served.persist.pool(), child).await?;
    assert_eq!(row.parent_session_id, Some(parent_id));
    assert_eq!(row.parent_via.as_deref(), Some("clear"));
    assert_eq!(
        causes(served.persist.pool(), row.id).await?,
        vec!["first", "cleared"]
    );
    served.db.cleanup().await
}

async fn primary_request(
    pool: &PgPool,
    session_id: i64,
    completed: Option<DateTime<Utc>>,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO requests.requests (
             session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
             status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id,
             created_at, completed_at)
         SELECT s.id, s.project_id, rm.id, '/v1/messages', false, 1, false, rs.id, '{}'::jsonb,
                '', '', rtt.id, rto.id, coalesce($2, now()), $2
           FROM sessions.sessions s, requests.methods rm, requests.statuses rs,
                requests.turn_types rtt, requests.turn_origins rto
          WHERE s.id = $1 AND rm.code = 'POST' AND rs.code = 'complete'
            AND rtt.code = 'user_prompt' AND rto.code = 'primary'
         RETURNING id",
    )
    .bind(session_id)
    .bind(completed)
    .fetch_one(pool)
    .await?)
}

struct Compaction {
    session: Uuid,
    session_id: i64,
    sighting: ProxySighting,
    reported: DateTime<Utc>,
}

async fn compaction(served: &Served) -> anyhow::Result<Compaction> {
    let session = Uuid::new_v4();
    report(
        &served.base,
        session,
        json!([started("startup", None, None)]),
    )
    .await?;
    let session_id = session_row(served.persist.pool(), session).await?.id;
    let base = (Utc::now() + Duration::seconds(5)).trunc_subsecs(3);
    let pool = served.persist.pool();
    primary_request(pool, session_id, Some(base)).await?;
    let root = primary_request(pool, session_id, None).await?;
    Ok(Compaction {
        session,
        session_id,
        sighting: ProxySighting {
            summary_sha256: [7; 32],
            root_request_id: root,
            sighted_at: base + Duration::minutes(2),
        },
        reported: base + Duration::minutes(1),
    })
}

async fn compacted_rows(pool: &PgPool, session_id: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM state.session_contexts
          WHERE session_id = $1 AND cause = 'compacted' AND client_reported_at IS NOT NULL",
    )
    .bind(session_id)
    .fetch_one(pool)
    .await?)
}

#[tokio::test]
async fn client_report_compacted_before_proxy_row_one_context() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let c = compaction(&served).await?;
    let event = context_event("compacted", Uuid::new_v4(), c.reported);
    report(&served.base, c.session, json!([event])).await?;
    served
        .persist
        .record_proxy_compaction(c.session_id, c.sighting)
        .await?;
    assert_eq!(
        causes(served.persist.pool(), c.session_id).await?,
        vec!["first", "compacted"]
    );
    assert_eq!(
        compacted_rows(served.persist.pool(), c.session_id).await?,
        1
    );
    served.db.cleanup().await
}

#[tokio::test]
async fn client_report_compacted_after_proxy_row_one_context() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let c = compaction(&served).await?;
    served
        .persist
        .record_proxy_compaction(c.session_id, c.sighting)
        .await?;
    let event = context_event("compacted", Uuid::new_v4(), c.reported);
    report(&served.base, c.session, json!([event])).await?;
    assert_eq!(
        causes(served.persist.pool(), c.session_id).await?,
        vec!["first", "compacted"]
    );
    assert_eq!(
        compacted_rows(served.persist.pool(), c.session_id).await?,
        1
    );
    served.db.cleanup().await
}

#[tokio::test]
async fn client_report_compacted_resent_counts_once() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let session = Uuid::new_v4();
    let event = context_event(
        "compacted",
        Uuid::new_v4(),
        Utc::now() + Duration::seconds(5),
    );
    report(&served.base, session, json!([event.clone()])).await?;
    let answer = report(&served.base, session, json!([event])).await?;
    assert_eq!(answer["failed"], json!([]));
    let row = session_row(served.persist.pool(), session).await?;
    assert_eq!(
        causes(served.persist.pool(), row.id).await?,
        vec!["first", "compacted"]
    );
    served.db.cleanup().await
}

#[tokio::test]
async fn client_report_permission_mode_fills_when_null() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let session = Uuid::new_v4();
    report(
        &served.base,
        session,
        json!([started("startup", None, None)]),
    )
    .await?;
    assert_eq!(
        session_row(served.persist.pool(), session)
            .await?
            .permission_mode,
        None
    );
    report(
        &served.base,
        session,
        json!([started("resume", None, Some("plan"))]),
    )
    .await?;
    let mode = json!({
        "event_id": Uuid::new_v4(),
        "at_ms": Utc::now().timestamp_millis(),
        "kind": "permission_mode",
        "mode": "bypassPermissions",
    });
    report(&served.base, session, json!([mode])).await?;
    assert_eq!(
        session_row(served.persist.pool(), session)
            .await?
            .permission_mode
            .as_deref(),
        Some("plan")
    );
    served.db.cleanup().await
}

#[tokio::test]
async fn client_report_take_kept_writes_pending_memo() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    crate::state_store::queue().set_accepting(true);
    let session = Uuid::new_v4();
    let take = json!({
        "event_id": Uuid::new_v4(),
        "at_ms": Utc::now().timestamp_millis(),
        "kind": "take_kept",
        "take_id": "t-1",
        "keys": [{ "source": "proxy-self-identity", "sha256": "abc" }],
    });
    let answer = report(&served.base, session, json!([take])).await?;
    assert_eq!(answer["failed"], json!([]));
    let id = session.to_string();
    assert!(crate::client_takes::pending_source(
        &id,
        "proxy-self-identity"
    ));
    let sink = crate::store::persistence::state::PgStateSink {
        persist: served.persist.clone(),
        machine: Uuid::new_v4(),
    };
    crate::state_store::writer::flush_once(crate::state_store::queue(), &sink, false).await;
    let state: Option<String> = sqlx::query_scalar(
        "SELECT value->>'state' FROM state.session_memos
          WHERE session_uuid = $1 AND kind = 'client_take' AND subkey = 't-1'",
    )
    .bind(session)
    .fetch_optional(served.persist.pool())
    .await?;
    assert_eq!(state.as_deref(), Some("pending"));
    served.db.cleanup().await
}

#[tokio::test]
async fn client_report_unknown_kind_fails_alone_and_the_turn_end_is_stored() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let session = Uuid::new_v4();
    let at = (Utc::now() - Duration::seconds(3)).trunc_subsecs(3);
    let unknown = context_event("something_new", Uuid::new_v4(), at);
    let broken = context_event("permission_mode", Uuid::new_v4(), at);
    let ended = json!({
        "event_id": Uuid::new_v4(),
        "at_ms": at.timestamp_millis(),
        "kind": "turn_ended",
        "turn": Uuid::new_v4(),
        "end": "answer",
        "duration_ms": 481_262,
    });
    let answer = report(
        &served.base,
        session,
        json!([unknown.clone(), ended.clone(), broken.clone()]),
    )
    .await?;
    assert_eq!(answer["accepted"], json!([ended["event_id"]]));
    let failed: Vec<&Value> = answer["failed"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| &row["event_id"])
        .collect();
    assert_eq!(failed, vec![&unknown["event_id"], &broken["event_id"]]);
    let error = answer["failed"][0]["error"].as_str().unwrap_or_default();
    assert!(error.contains("something_new"), "{error}");
    let stored: (DateTime<Utc>, Option<String>, Option<i64>) = sqlx::query_as(
        "SELECT e.ended_at, e.outcome, e.duration_ms
           FROM state.session_turn_ends e
           JOIN sessions.sessions s ON s.id = e.session_id
          WHERE s.session_uuid = $1",
    )
    .bind(session)
    .fetch_one(served.persist.pool())
    .await?;
    assert_eq!(stored, (at, Some("answer".to_owned()), Some(481_262)));
    served.db.cleanup().await
}
