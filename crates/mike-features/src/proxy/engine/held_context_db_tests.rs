use std::time::Duration;

use bytes::Bytes;
use chrono::Utc;
use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::filter::FilterConfig;
use crate::lesson_cache::{LessonSnapshot, SessionHoldings};
use crate::pipeline::held;
use crate::reminders::stage_test_support::{StageCtxFixture, make_ctx};
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{
    TestDbHandle, acquire_ephemeral_db, seed_project, starve_pool,
};
use mike_base::session_state::contexts::{ClientCause, ClientEvent, Reporter};
use mike_base::session_state::current;

async fn seeded_session(persist: &PersistHandle) -> anyhow::Result<(Uuid, i64)> {
    let project = seed_project(persist.pool(), "/held-context-db/project").await?;
    let session = Uuid::new_v4();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now() - interval '1 hour', now()) RETURNING id",
    )
    .bind(session)
    .bind(project)
    .fetch_one(persist.pool())
    .await?;
    Ok((session, id))
}

async fn compacted_now(persist: &PersistHandle, session_id: i64) -> anyhow::Result<()> {
    let event = ClientEvent {
        event_id: Uuid::new_v4(),
        at: Utc::now(),
    };
    let row = persist
        .record_context_start(session_id, ClientCause::Compacted, Reporter::Tether, event)
        .await?;
    anyhow::ensure!(row.is_some(), "the report writes a context row");
    Ok(())
}

async fn begin_with(persist: PersistHandle, session: &str) -> anyhow::Result<()> {
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist);
    let resolved = state.resolve_session_toggles(session);
    let (filter_cfg, snapshot) = (FilterConfig::default(), LessonSnapshot::default());
    let origin = TurnOrigin::Primary;
    let ctx = make_ctx(StageCtxFixture {
        state: &state,
        session_toggles: &resolved,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &snapshot,
        turn_origin: &origin,
        session_id: session,
        cwd: "proj",
        project_id: None,
        is_tool_loop: false,
        subagent_persona: None,
    });
    let body = Bytes::from_static(br#"{"messages":[{"role":"user","content":"hi"}]}"#);
    held::begin(&ctx, &body).await;
    Ok(())
}

async fn db() -> anyhow::Result<TestDbHandle> {
    acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))
}

#[tokio::test]
async fn context_row_survives_fresh_handle() -> anyhow::Result<()> {
    let db = db().await?;
    let writer = db.persist().await?;
    let (session, session_id) = seeded_session(&writer).await?;
    compacted_now(&writer, session_id).await?;
    let written = writer.current_context(session_id).await?;
    drop(writer);
    let key = session.to_string();
    assert!(!current::known(&key));
    begin_with(db.persist().await?, &key).await?;
    let loaded = current::current(&key);
    assert_eq!(
        loaded.as_ref().map(|row| row.id),
        written.as_ref().map(|row| row.id)
    );
    assert_eq!(
        loaded.map(|row| row.began_at),
        written.map(|row| row.began_at)
    );
    db.cleanup().await
}

#[tokio::test]
async fn current_context_unknown_keeps_lessons_held() -> anyhow::Result<()> {
    let db = db().await?;
    let persist = db.persist().await?;
    let (session, session_id) = seeded_session(&persist).await?;
    let key = session.to_string();
    let holdings = SessionHoldings::default();
    holdings.hold(&key, &[(41, 1)]);
    compacted_now(&persist, session_id).await?;
    let stall = starve_pool(persist.pool(), Duration::from_secs(2)).await?;
    begin_with(persist.clone(), &key).await?;
    assert!(
        !current::known(&key),
        "the load ran past its budget, so the context is unknown"
    );
    assert!(
        holdings.holds(&key, 41, 1),
        "an unknown context keeps the lesson held rather than sending it again"
    );
    stall.abort();
    assert!(stall.await.is_err_and(|stopped| stopped.is_cancelled()));
    begin_with(persist, &key).await?;
    assert!(current::known(&key));
    assert!(
        !holdings.holds(&key, 41, 1),
        "once the newer context is read, the lesson is offerable again"
    );
    db.cleanup().await
}
