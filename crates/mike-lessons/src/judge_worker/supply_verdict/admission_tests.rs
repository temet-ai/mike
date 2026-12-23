use std::sync::Arc;

use chrono::{Duration, Utc};
use secrecy::SecretString;
use serde_json::json;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{Tick, run_tick};
use crate::config::ProxyConfig;
use crate::feature_toggles::FeatureToggles;
use crate::llm::link_state;
use crate::machine_state::{Capability, CapabilityRow};
use crate::state::AppState;
use crate::state_store::LinkRow;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, lesson};

fn noul(value: f64) -> serde_json::Value {
    json!({"type": "noul", "noul": value})
}

async fn jev_that_answers_all_but(unanswered: &str) -> MockServer {
    let server = MockServer::start().await;
    let reply = |answers: serde_json::Value| {
        ResponseTemplate::new(200).set_body_json(json!({
            "model": "typesafe/jev-1.14",
            "answers": answers,
            "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
        }))
    };
    Mock::given(method("POST"))
        .and(path("/alpha/decisions"))
        .and(body_string_contains(unanswered))
        .respond_with(reply(json!({"situation_met": noul(0.9)})))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/alpha/decisions"))
        .respond_with(reply(json!({
            "situation_met": noul(0.9),
            "next_message_corrects_memory": noul(0.1),
            "acted_on_memory": noul(0.9)
        })))
        .mount(&server)
        .await;
    server
}

async fn judging_state(f: &Fixture, jev: &MockServer) -> anyhow::Result<AppState> {
    let mut config = ProxyConfig::for_tests_in_memory();
    config.set_openrouter_base_url(jev.uri());
    let mut state = AppState::new(config).await?;
    state.persist = Some(f.handle.clone());
    state
        .steerer_openrouter_key
        .store(Arc::new(Some(SecretString::from("sk-test".to_owned()))));
    state.in_force.set_toggles(FeatureToggles {
        judge_lessons: true,
        decisions: true,
        ..FeatureToggles::default()
    });
    Ok(state)
}

#[tokio::test]
async fn run_tick_with_claude_failing_stores_jev_verdicts_after_an_item_jev_leaves_unanswered()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    super::rejudge_tests::admitted_while_claude_is_failing(&f).await?;
    f.handle
        .record_capabilities(&[CapabilityRow::new(
            Capability::ClaudeCli,
            false,
            Some("no claude on this machine".to_owned()),
        )])
        .await?;
    let supplied = [
        lesson(f.lessons[0], "proxy", None),
        lesson(f.lessons[1], "proxy", None),
    ];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &supplied, Default::default())
        .await?;
    let jev = jev_that_answers_all_but("Run the narrow test first").await;
    let state = judging_state(&f, &jev).await?;

    let now = Utc::now() + Duration::hours(1);
    let Tick::Ran(pass) = run_tick(&state, &f.handle, now).await else {
        anyhow::bail!("the pass did not run while only claude was failing");
    };
    assert_eq!((pass.judged, pass.failed, pass.rate_limited), (1, 0, true));

    let rows = f
        .handle
        .lessons()
        .supplied_items_for_session(f.session, 10, 0)
        .await?;
    let of = |lesson: i64| rows.iter().find(|row| row.lesson_id == Some(lesson));
    let judged = of(f.lessons[1]).ok_or_else(|| anyhow::anyhow!("no answered item"))?;
    assert_eq!(judged.verdict.as_deref(), Some("used"));
    let waiting = of(f.lessons[0]).ok_or_else(|| anyhow::anyhow!("no unanswered item"))?;
    assert_eq!(waiting.verdict, None);
    assert_eq!(waiting.judge_outcome.as_deref(), Some("rate_limited"));
    assert!(waiting.judge_retry_after.is_some_and(|at| at > now));

    link_state::save(&link_state::provider_key("claude"), LinkRow::default());
    f._db.cleanup().await?;
    Ok(())
}
