use std::sync::{Arc, Mutex, PoisonError};

use chrono::Utc;
use uuid::Uuid;

use super::rows_tests::{asked_bodies, reply, stub};
use super::{Candidate, Context, POINT, apply, is_held};
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::{LlmCallRecord, LlmUsageSink, OpenRouterClient, RoleSpend};
use crate::session_state::actors::calls;
use crate::session_state::actors::{DEFAULT_DAILY_CALL_CAP, SessionView};
use crate::session_state::{ContextCause, ContextRow, SessionKind, current};
use crate::settings::SettingsOverlay;
use crate::state_store::writer::flush_once;
use crate::state_store::{queue, session_memos};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::PgStateSink;
use crate::store::persistence::test_support::acquire_ephemeral_db;

#[derive(Default)]
struct Recording {
    calls: Mutex<Vec<LlmCallRecord>>,
}

impl Recording {
    fn recorded(&self) -> Vec<LlmCallRecord> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl LlmUsageSink for Recording {
    fn record(&self, call: LlmCallRecord) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }

    fn spent_today(&self) -> RoleSpend {
        RoleSpend::default()
    }
}

fn recording_decider(
    server: &wiremock::MockServer,
    persist: &PersistHandle,
    sink: Arc<Recording>,
) -> anyhow::Result<Decider> {
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(server.uri()),
        None,
    )?
    .with_usage_sink(sink as Arc<dyn LlmUsageSink>);
    Decider::with_mode(
        &client,
        persist,
        &SettingsOverlay::default(),
        POINT,
        DecisionMode::On,
    )
    .ok_or_else(|| anyhow::anyhow!("no decider"))
}

fn lessons() -> Vec<Candidate<'static>> {
    [
        (1, "use scripts/cx"),
        (2, "never cargo clean"),
        (3, "tag first"),
    ]
    .into_iter()
    .map(|(id, text)| Candidate {
        id,
        kind: "correction",
        text,
        situational: false,
    })
    .collect()
}

fn context(session: &str) -> Context<'_> {
    Context {
        session,
        request_id: 1,
        text: "editing the parser",
        ..Context::default()
    }
}

async fn known_session(
    persist: &PersistHandle,
    session_id: i64,
    kind: SessionKind,
    calls_24h: i64,
) -> anyhow::Result<Uuid> {
    let uuid = Uuid::new_v4();
    let project = persist.sentinel_project_id().await?;
    sqlx::query("INSERT INTO sessions.sessions (id, session_uuid, project_id, kind, first_seen, last_seen) OVERRIDING SYSTEM VALUE VALUES ($1, $2, $3, $4, now(), now())")
        .bind(session_id).bind(uuid).bind(project).bind(kind.as_str()).execute(persist.pool()).await?;
    let epoch = persist.id_cache.session_epoch();
    persist.id_cache.remember_session(epoch, uuid, session_id);
    seen(session_id, uuid, kind, calls_24h);
    Ok(uuid)
}

fn seen(session_id: i64, uuid: Uuid, kind: SessionKind, calls_24h: i64) {
    calls::remember([SessionView {
        session_uuid: Some(uuid),
        kind: Some(kind),
        last_active_at: Some(Utc::now()),
        calls_24h,
        ..SessionView::unknown(session_id)
    }]);
}

fn enter_context(session: &str, id: i64) {
    current::remember(
        session,
        ContextRow {
            id,
            began_at: Utc::now(),
            cause: ContextCause::First,
            summary_sha256: None,
        },
    );
}

#[tokio::test]
async fn lesson_supply_skips_print_session_and_adds_no_lessons() -> anyhow::Result<()> {
    calls::clear();
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(200, reply(&[(1, 0.9), (2, 0.9), (3, 0.9)])).await;
    let sink = Arc::new(Recording::default());
    let decider = recording_decider(&server, &persist, sink.clone())?;
    let session = known_session(&persist, 990_001, SessionKind::Print, 0)
        .await?
        .to_string();

    let kept = apply(&decider, &context(&session), &lessons()).await;

    assert!(kept.is_empty(), "{kept:?}");
    assert!(asked_bodies(&server).await.is_empty());
    assert!(sink.recorded().is_empty());
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn lesson_supply_call_record_carries_session() -> anyhow::Result<()> {
    calls::clear();
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(200, reply(&[(1, 0.9), (2, 0.2), (3, 0.9)])).await;
    let sink = Arc::new(Recording::default());
    let decider = recording_decider(&server, &persist, sink.clone())?;
    let session = known_session(&persist, 990_002, SessionKind::Interactive, 0)
        .await?
        .to_string();

    let kept = apply(&decider, &context(&session), &lessons()).await;

    assert_eq!(kept, vec![1, 3]);
    let recorded = sink.recorded();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].session_id, Some(990_002));
    assert_eq!(recorded[0].actor, Some("lesson_supply"));
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn lesson_supply_over_cap_keeps_held_lessons_and_asks_nothing() -> anyhow::Result<()> {
    calls::clear();
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(200, reply(&[(1, 0.9), (2, 0.2)])).await;
    let sink = Arc::new(Recording::default());
    let decider = recording_decider(&server, &persist, sink)?;
    let uuid = known_session(&persist, 990_003, SessionKind::Interactive, 0).await?;
    let session = uuid.to_string();
    let first = apply(&decider, &context(&session), &lessons()[..2]).await;
    assert_eq!(first, vec![1]);

    sqlx::query("INSERT INTO llm.calls (role, model, outcome, session_id, actor) SELECT 'decision', 'test/model', 'ok', 990003, 'lesson_supply' FROM generate_series(1, $1)")
        .bind(DEFAULT_DAILY_CALL_CAP).execute(persist.pool()).await?;
    let over = apply(&decider, &context(&session), &lessons()).await;

    assert_eq!(
        over, first,
        "the lessons the context holds stay as they are"
    );
    assert_eq!(
        asked_bodies(&server).await.len(),
        1,
        "nothing is asked over the cap"
    );
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn lesson_decided_once_per_context_survives_restart() -> anyhow::Result<()> {
    calls::clear();
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    queue().set_accepting(true);
    let server = stub(200, reply(&[(1, 0.9), (2, 0.2)])).await;
    let sink = Arc::new(Recording::default());
    let decider = recording_decider(&server, &persist, sink)?;
    let session = super::rows_tests::ready_session(&persist).await?;
    let asked = &lessons()[..2];
    enter_context(&session, 11);
    assert_eq!(apply(&decider, &context(&session), asked).await, vec![1]);
    let sink_rows = PgStateSink {
        persist: persist.clone(),
        machine: Uuid::new_v4(),
    };
    flush_once(queue(), &sink_rows, true).await;
    assert!(queue().is_empty());

    session_memos().forget_all();
    session_memos().install_source(Arc::new(persist.clone()));
    let _primed =
        crate::state_store::prime_session(&session, std::time::Duration::from_secs(10)).await;
    let again = apply(&decider, &context(&session), asked).await;
    assert_eq!(again, vec![1]);
    assert!(is_held(&session, 2));
    assert_eq!(
        asked_bodies(&server).await.len(),
        1,
        "no second question in the context"
    );

    enter_context(&session, 12);
    assert!(!is_held(&session, 2));
    assert_eq!(apply(&decider, &context(&session), asked).await, vec![1]);
    let bodies = asked_bodies(&server).await;
    assert_eq!(bodies.len(), 2, "a new context is asked again");
    assert!(bodies[1].contains("lesson_1") && bodies[1].contains("lesson_2"));
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn lesson_supply_cold_state_makes_no_model_call() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(200, reply(&[(1, 0.9)])).await;
    let sink = Arc::new(Recording::default());
    let decider = recording_decider(&server, &persist, sink)?;
    let session = Uuid::new_v4().to_string();
    let kept = apply(&decider, &context(&session), &lessons()).await;
    assert!(kept.is_empty());
    assert!(asked_bodies(&server).await.is_empty());
    db.cleanup().await
}

#[tokio::test]
async fn deferred_supply_is_consumed_by_the_next_request_without_reasking() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(200, reply(&[(1, 0.9), (2, 0.2)])).await;
    let sink = Arc::new(Recording::default());
    let decider = recording_decider(&server, &persist, sink)?;
    let session = super::rows_tests::ready_session(&persist).await?;
    let context = Context {
        defer: true,
        ..context(&session)
    };
    let lessons = lessons();
    let candidates = &lessons[..2];
    assert!(apply(&decider, &context, candidates).await.is_empty());
    assert!(apply(&decider, &context, candidates).await.is_empty());
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        super::background::wait_for(&session, 0),
    )
    .await?;
    assert_eq!(apply(&decider, &context, candidates).await, vec![1]);
    assert_eq!(asked_bodies(&server).await.len(), 1);
    assert!(is_held(&session, 2));
    db.cleanup().await
}
