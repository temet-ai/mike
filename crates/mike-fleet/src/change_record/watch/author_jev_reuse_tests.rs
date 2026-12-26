use serde_json::json;

use super::*;
use crate::launch::fleet::decisions::test_support::jev_decider_with;
use crate::llm::decisions::typed_stub;
use crate::store::persistence::test_support::acquire_ephemeral_db;

async fn stub_first_then(first: &str, then: &str) -> wiremock::MockServer {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    for (pick, other, priority, times) in [(first, then, 1, 1), (then, first, 2, 10)] {
        let mut value = choice_body(WHO, pick, &[other, "unknown"]);
        value["answers"][WRITES] = json!({"type": "noul", "noul": 0.9});
        Mock::given(method("POST"))
            .and(path(typed_stub::PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(value))
            .up_to_n_times(times)
            .with_priority(priority)
            .mount(&server)
            .await;
    }
    server
}

async fn times_asked(server: &wiremock::MockServer) -> Option<usize> {
    server.received_requests().await.map(|all| all.len())
}

fn judged(session: i64) -> Verdict {
    named(session, 0.8)
}

async fn asked_about(decider: &Decider, facts: &Facts<'_>) -> Option<Verdict> {
    let answered = ask(decider, &[3, 7], &[*facts]).await;
    answered.verdicts.first().copied()
}

#[tokio::test]
async fn ask_a_second_look_at_the_same_facts_keeps_the_first_answer_without_a_call()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub_first_then("s7", "s3").await;
    let decider = jev_decider(&server, &persist, POINT, DecisionMode::On);
    let runs = [run(3), run(7)];
    let facts = Facts {
        path: "a.rs",
        calls: &[],
        runs: &runs,
        after: None,
        changed: now_window(),
    };
    assert_eq!(asked_about(&decider, &facts).await, Some(judged(7)));
    assert_eq!(asked_about(&decider, &facts).await, Some(judged(7)));
    assert_eq!(times_asked(&server).await, Some(1));
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn ask_a_second_look_with_a_new_edit_asks_again_and_takes_the_new_answer()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub_first_then("s7", "s3").await;
    let decider = jev_decider(&server, &persist, POINT, DecisionMode::On);
    let runs = [run(3), run(7)];
    let late = [edit(3, "late")];
    let first = Facts {
        path: "a.rs",
        calls: &[],
        runs: &runs,
        after: None,
        changed: now_window(),
    };
    let second = Facts {
        calls: &late,
        ..first
    };
    assert_eq!(asked_about(&decider, &first).await, Some(judged(7)));
    assert_eq!(asked_about(&decider, &second).await, Some(judged(3)));
    assert_eq!(times_asked(&server).await, Some(2));
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn ask_takes_no_answer_given_in_another_mode_or_by_another_model() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub_first_then("s7", "s3").await;
    let newer = crate::settings::SettingsOverlay {
        decisions_local_model: "a-newer-model".to_owned(),
        ..crate::settings::SettingsOverlay::default()
    };
    let shadow = jev_decider(&server, &persist, POINT, DecisionMode::Shadow);
    let on = jev_decider(&server, &persist, POINT, DecisionMode::On);
    let on_newer = jev_decider_with(&server, &persist, POINT, DecisionMode::On, &newer);
    let runs = [run(3), run(7)];
    let facts = Facts {
        path: "a.rs",
        calls: &[],
        runs: &runs,
        after: None,
        changed: now_window(),
    };
    asked_about(&shadow, &facts).await;
    assert_eq!(times_asked(&server).await, Some(1));
    assert_eq!(asked_about(&on, &facts).await, Some(judged(3)));
    assert_eq!(times_asked(&server).await, Some(2));
    assert_eq!(asked_about(&on_newer, &facts).await, Some(judged(3)));
    assert_eq!(times_asked(&server).await, Some(3));
    assert_eq!(asked_about(&on_newer, &facts).await, Some(judged(3)));
    assert_eq!(times_asked(&server).await, Some(3));
    persist.pool().close().await;
    db.cleanup().await
}
