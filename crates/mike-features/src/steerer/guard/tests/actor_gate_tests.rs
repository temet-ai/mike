use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::json;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::actor_test_support::{remember_view, view};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::{LlmCallRecord, LlmUsageSink, OpenRouterClient, RoleSpend};
use crate::session_state::SessionKind;
use crate::settings::SettingsOverlay;
use crate::steerer::guard::jev_seam::GuardDeciders;
use crate::store::persistence::test_support::acquire_ephemeral_db;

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
    let session = 970_001;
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
