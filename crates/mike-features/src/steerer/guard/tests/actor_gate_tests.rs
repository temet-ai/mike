use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::json;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::actor_test_support::{SessionShape, remember_view, seed_shaped_session, view};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::{LlmCallRecord, LlmUsageSink, OpenRouterClient, RoleSpend};
use crate::session_state::SessionKind;
use crate::session_state::actors::calls;
use crate::settings::SettingsOverlay;
use crate::steerer::guard::jev_seam::GuardDeciders;
use crate::steerer::guard::{GuardTurn, Trigger, actor_gate};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

async fn session(persist: &PersistHandle, kind: SessionKind) -> anyhow::Result<i64> {
    let project = seed_project(
        persist.pool(),
        &format!("/srv/guard-policy-{}", uuid::Uuid::new_v4()),
    )
    .await?;
    Ok(
        seed_shaped_session(persist.pool(), project, SessionShape::live(kind))
            .await?
            .id,
    )
}

pub(super) fn turn<'a>(
    persist: &'a PersistHandle,
    llm: &'a OpenRouterClient,
    session_db_id: i64,
) -> GuardTurn<'a> {
    GuardTurn {
        persist,
        llm,
        decisions: None,
        jev: GuardDeciders::default(),
        steerer_id: 0,
        bundle_id: None,
        session_db_id,
        session_uuid: None,
        operator_turn_id: 0,
        trigger: Trigger::TurnEnd,
        trigger_request_id: None,
        agent_id: None,
        persona: None,
        text: String::new(),
        verifier_pattern: None,
        toggle_on: true,
        turn_judge_live: false,
        note_limits: None,
        now: chrono::Utc::now(),
    }
}

pub(super) fn client() -> anyhow::Result<OpenRouterClient> {
    Ok(OpenRouterClient::new(
        "test-key".to_owned(),
        "test-guard-model".to_owned(),
        None,
        None,
    )?)
}

#[tokio::test]
async fn turn_guard_cold_eligible_session_is_admitted_on_first_evaluation() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let client = client()?;
    for kind in [
        SessionKind::Interactive,
        SessionKind::Stage,
        SessionKind::Unknown,
    ] {
        let session = session(&persist, kind).await?;
        calls::forget(session);
        assert!(!actor_gate::leaves_alone(&turn(&persist, &client, session)).await);
        remember_view(view(session, SessionKind::Print));
        assert!(!actor_gate::leaves_alone(&turn(&persist, &client, session)).await);
    }
    db.cleanup().await
}

#[tokio::test]
async fn turn_guard_current_print_kind_overrides_stale_eligible_view() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let client = client()?;
    let session = session(&persist, SessionKind::Print).await?;
    remember_view(view(session, SessionKind::Interactive));
    assert!(actor_gate::leaves_alone(&turn(&persist, &client, session)).await);
    db.cleanup().await
}

#[tokio::test]
async fn turn_guard_current_policy_preserves_recent_end_and_activity_window() -> anyhow::Result<()>
{
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let client = client()?;
    let session = session(&persist, SessionKind::Interactive).await?;
    sqlx::query(
        "UPDATE sessions.sessions SET ended_at = now(), ended_reason = 'released' WHERE id = $1",
    )
    .bind(session)
    .execute(persist.pool())
    .await?;
    assert!(!actor_gate::leaves_alone(&turn(&persist, &client, session)).await);
    sqlx::query("UPDATE sessions.sessions SET last_seen = now() - interval '2 days', ended_at = now() - interval '2 days' WHERE id = $1")
        .bind(session)
        .execute(persist.pool())
        .await?;
    assert!(actor_gate::leaves_alone(&turn(&persist, &client, session)).await);
    db.cleanup().await
}

#[tokio::test]
async fn turn_guard_unavailable_state_does_not_reuse_cached_permission() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let client = client()?;
    let session = session(&persist, SessionKind::Interactive).await?;
    remember_view(view(session, SessionKind::Interactive));
    persist.pool().close().await;
    assert!(actor_gate::leaves_alone(&turn(&persist, &client, session)).await);
    assert!(calls::cached(session).is_none());
    db.cleanup().await
}

#[derive(Default)]
struct Recording {
    calls: Mutex<Vec<LlmCallRecord>>,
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

#[tokio::test]
async fn turn_guard_point_skips_print_session_without_call() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let session = session(&persist, SessionKind::Print).await?;
    remember_view(view(session, SessionKind::Print));
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let sink = Arc::new(Recording::default());
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(server.uri()),
        None,
    )?
    .with_usage_sink(Arc::clone(&sink) as Arc<dyn LlmUsageSink>);
    let deciders = GuardDeciders::for_turn(&client, &persist, true, &SettingsOverlay::default());
    let Some(decider) = deciders.ended_on else {
        anyhow::bail!("the ended_on point is on by default");
    };

    let asked = decider
        .ask(
            "ended_on_test",
            json!({}),
            BTreeMap::new(),
            DecisionSubject {
                session_id: Some(session),
                operator_turn_id: Some(1),
                ..DecisionSubject::default()
            },
            json!({}),
        )
        .await;

    assert!(
        asked
            .error
            .as_deref()
            .is_some_and(|e| e.starts_with(crate::llm::decisions::point::SKIPPED_PREFIX)),
        "asked: {asked:?}"
    );
    assert_eq!(server.received_requests().await.map_or(0, |r| r.len()), 0);
    assert!(
        sink.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    );
    persist.pool().close().await;
    db.cleanup().await
}
