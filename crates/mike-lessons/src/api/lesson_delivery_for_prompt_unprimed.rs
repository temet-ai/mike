use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use futures::future::BoxFuture;
use serde_json::json;
use uuid::Uuid;

use super::{ForPromptRequest, deadline::typed};
use crate::config::ProxyConfig;
use crate::lesson_delivery::CLIENT_ROUTE;
use crate::state::AppState;
use crate::state_store::{MemoSource, REQUEST_PRIME_BUDGET, SessionRows, session_memos};
use crate::store::persistence::PersistError;

const TIMER_TICK: Duration = Duration::from_millis(1);
const PROJECT: &str = "/srv/project";
const PROJECT_ID: i64 = 7;

struct Stalls;

impl MemoSource for Stalls {
    fn load_session(&self, _session: Uuid) -> BoxFuture<'_, Result<SessionRows, PersistError>> {
        Box::pin(futures::future::pending())
    }
}

struct Answers;

impl MemoSource for Answers {
    fn load_session(&self, _session: Uuid) -> BoxFuture<'_, Result<SessionRows, PersistError>> {
        Box::pin(async { Ok(SessionRows::default()) })
    }
}

async fn lessons_on() -> anyhow::Result<AppState> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.mod_lesson_delivery = true;
    toggles.recall_injector = true;
    state.in_force.set_toggles(toggles);
    state.lesson_cache.store(Arc::new(
        crate::lesson_cache::LessonSnapshot::from_topic_fixtures(
            PROJECT_ID,
            vec![
                (
                    "Run the narrow check before the full suite",
                    Some("narrow-checks"),
                    false,
                ),
                (
                    "How the narrow check picks its tests",
                    Some("narrow-checks"),
                    true,
                ),
            ],
        ),
    ));
    crate::features_settings::register();
    state
        .in_force
        .set_settings(crate::settings::apply_db_rows_to_overlay(
            [("reminders.inject_lessons".to_owned(), json!(true))]
                .into_iter()
                .collect(),
        ));
    Ok(state)
}

fn request(session: Uuid) -> Json<ForPromptRequest> {
    Json(ForPromptRequest {
        session: session.to_string(),
        project: PROJECT.to_owned(),
        prompt: "how do I run the narrow check".to_owned(),
        held: Vec::new(),
        held_versions: None,
        placed_versions: None,
        _refresh: false,
        cwd: None,
        card: false,
        tool_context: None,
        model: serde_json::Value::Null,
        project_id: None,
    })
}

#[tokio::test]
async fn for_prompt_unprimed_session_waits_at_most_50ms_and_withholds() -> anyhow::Result<()> {
    let state = lessons_on().await?;
    tokio::time::pause();

    session_memos().install_source(Arc::new(Answers));
    let primed_session = Uuid::new_v4();
    state
        .session_places
        .set(primed_session.to_string(), PROJECT_ID);
    let control = typed(State(state.clone()), request(primed_session))
        .await
        .map_err(|status| anyhow::anyhow!("control answered {status}"))?;
    assert!(control.memory_grammar.is_some());
    assert!(
        !control.lessons.is_empty(),
        "the primed control run offers the lesson"
    );
    assert!(
        control.topic_catalog.is_some(),
        "the primed control run names the topic"
    );

    session_memos().install_source(Arc::new(Stalls));
    let started = tokio::time::Instant::now();
    let answer = typed(State(state), request(Uuid::new_v4()))
        .await
        .map_err(|status| anyhow::anyhow!("route answered {status}"))?;
    let waited = started.elapsed();
    assert!(waited >= REQUEST_PRIME_BUDGET);
    assert!(waited <= REQUEST_PRIME_BUDGET + TIMER_TICK);
    assert_eq!(answer.arm, CLIENT_ROUTE);
    assert!(answer.lessons.is_empty());
    assert_eq!(answer.topic_catalog, None);
    assert_eq!(answer.memory_grammar, None);
    assert!(answer.memory_topics.is_empty());
    Ok(())
}
