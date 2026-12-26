use chrono::{Duration, Utc};
use serde_json::json;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{Tick, run_tick};
use crate::config::ProxyConfig;
use crate::feature_toggles::FeatureToggles;
use crate::llm::decisions::typed_stub;
use crate::llm::link_state;
use crate::machine_state::{Capability, CapabilityRow};
use crate::reminders::supply_floor::rows_tests::stub;
use crate::state::AppState;
use crate::state_store::LinkRow;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, lesson};
use crate::store::persistence::test_support::seed_machine;

fn noul(value: f64) -> serde_json::Value {
    json!({"type": "noul", "noul": value})
}

async fn jev_that_answers_all_but(unanswered: &str) -> MockServer {
    let server = MockServer::start().await;
    let reply = |answers: serde_json::Value| {
        ResponseTemplate::new(200).set_body_json(json!({
            "model": "small-1",
            "answers": answers,
            "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
        }))
    };
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .and(body_string_contains(unanswered))
        .respond_with(reply(json!({"situation_met": noul(0.9)})))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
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
    let config = ProxyConfig::for_tests_in_memory();
    let mut state = AppState::new(config).await?;
    state.persist = Some(f.handle.clone());
    state
        .in_force
        .update_settings(|settings| typed_stub::answer_from(settings, &jev.uri()));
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

#[tokio::test]
async fn a_machine_that_cannot_reach_our_model_lets_another_one_judge() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let supplied = [lesson(f.lessons[0], "proxy", None)];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &supplied, Default::default())
        .await?;
    let mut machines = Vec::new();
    for _ in 0..2 {
        let machine = seed_machine(f.handle.pool(), uuid::Uuid::new_v4()).await?;
        machines.push((machine, f.handle.clone().as_machine(machine)));
    }
    let holder = async || -> anyhow::Result<Option<uuid::Uuid>> {
        Ok(sqlx::query_scalar(
            "SELECT machine_uuid FROM llm.worker_leases WHERE role = 'supply_verdict'",
        )
        .fetch_optional(f.handle.pool())
        .await?)
    };
    let down = stub(503, json!({})).await;
    let up = jev_that_answers_all_but("a text no item has").await;
    let now = Utc::now() + Duration::hours(1);

    let (_, cut_off) = &machines[0];
    let mut state = judging_state(&f, &down).await?;
    state.persist = Some(cut_off.clone());
    let Tick::Ran(pass) = run_tick(&state, cut_off, now).await else {
        anyhow::bail!("the first machine did not take the role");
    };
    assert_eq!((pass.judged, pass.rate_limited), (0, true));
    assert_eq!(holder().await?, None, "the role is given back");

    let (reaching, persist) = &machines[1];
    let mut state = judging_state(&f, &up).await?;
    state.persist = Some(persist.clone());
    let Tick::Ran(pass) = run_tick(&state, persist, now + Duration::hours(3)).await else {
        anyhow::bail!("the second machine did not take over");
    };
    assert_eq!(pass.judged, 1);
    assert_eq!(holder().await?, Some(*reaching), "it keeps the role");
    f._db.cleanup().await
}
