use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;

use super::{ClassificationLane, spawn_text_origin};
use crate::actor_test_support::{remember_view, view};
use crate::session_state::actors::SessionView;
use crate::session_state::{KindRule, SessionKind};
use crate::state::AppState;
use crate::store::operator_turns::RecordedPrompt;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::pool_classes::PoolClasses;
use crate::wire::genuine::{PromptInput, SessionPromptFacts, classify_prompt};

const SESSION: i64 = 910_696;
const TYPED_INTO: &str = "claude-cli/2.1.400 (external, cli)";
const PRINT_RUN: &str = "claude-cli/2.1.400 (external, sdk-cli)";

async fn state_that_would_ask() -> anyhow::Result<AppState> {
    let mut state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    let pool = PgPoolOptions::new().connect_lazy("postgres://localhost/text_origin_fixture")?;
    state.base.persist = Some(PersistHandle::from_pools(PoolClasses::single(pool)));
    state
        .steerer_openrouter_key
        .store(Arc::new(Some(secrecy::SecretString::new("sk-test".into()))));
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.decisions = true;
    state.in_force.set_toggles(toggles);
    anyhow::ensure!(state.decision_env().is_some(), "decisions are not on");
    remember_view(SessionView {
        kind_rule: Some(KindRule::EntrypointCli),
        ..view(SESSION, SessionKind::Interactive)
    });
    Ok(state)
}

fn calls_for(state: &AppState, user_agent: &str, text: &str) -> usize {
    let class = classify_prompt(&PromptInput {
        text,
        last_user_message: None,
        author: "operator",
        has_agent_id: false,
        session: SessionPromptFacts::of(Some(user_agent), None),
    });
    let recorded = RecordedPrompt {
        class,
        request_id: 1,
        session_db_id: SESSION,
    };
    let body = bytes::Bytes::from_static(b"{}");
    let lane = ClassificationLane {
        last_user_message: text,
        is_tool_loop: false,
        has_agent_id: false,
        user_agent: Some(user_agent),
        request_body: &body,
        session_id: "text-origin-calls",
    };
    let before = state.tracker.len();
    spawn_text_origin(state, Some(recorded), text, &lane, "operator");
    state.tracker.len() - before
}

#[tokio::test]
async fn text_origin_is_called_only_for_a_prompt_no_rule_decided() -> anyhow::Result<()> {
    let state = state_that_would_ask().await?;
    let person = "no, keep the old name for that column";
    assert_eq!(calls_for(&state, TYPED_INTO, person), 1);
    assert_eq!(calls_for(&state, PRINT_RUN, person), 0, "a print run");
    let program = "TemeT: the review found two problems, fix them";
    assert_eq!(calls_for(&state, TYPED_INTO, program), 0, "TemeT");
    let peer = "<hc from=\"mike-coordinator\">please rebase</hc>";
    assert_eq!(calls_for(&state, TYPED_INTO, peer), 0, "a peer");
    Ok(())
}
