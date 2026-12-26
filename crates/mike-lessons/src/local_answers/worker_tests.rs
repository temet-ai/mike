use std::time::{Duration, Instant};

use serde_json::json;
use uuid::Uuid;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{Asker, on_the_named_machine};
use crate::local_answers::LocalAnswerSettings;
use crate::local_answers::ask::client;
use crate::parts::PartSettings as _;
use crate::store::persistence::PersistHandle;
use crate::store::test_support::TestDb;
use crate::worker_state::Skip;

#[test]
fn only_the_named_machine_asks_the_local_model() {
    let (named, other) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let refused = |named, here| {
        on_the_named_machine("omit", named, here)
            .err()
            .map(|refusal| refusal.skip)
    };
    assert_eq!(refused(Some(named), Some(named)), None);
    assert_eq!(
        refused(Some(named), Some(other)),
        Some(Skip::DisabledSetting)
    );
    assert_eq!(refused(None, Some(other)), Some(Skip::CannotServe));
    assert_eq!(refused(Some(named), None), Some(Skip::NoHostMachine));
}

async fn seed_turn(
    persist: &PersistHandle,
    next_message: &str,
    hours_ago: i32,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.records
             (point, mode, question_set, question_set_hash, model_requested, state, questions,
              request_body, outcome, applied, created_at)
         VALUES ('turn_judge', 'on', 'test_v1', 'h', 'typesafe/jev-1.14',
                 jsonb_build_object('operator_request', 'Fix the tab',
                                    'assistant_turn_end', 'Done.',
                                    'operator_next_message', $1::text),
                 '{}', '{}', 'ok', 'sent', now() - make_interval(hours => $2))",
    )
    .bind(next_message)
    .bind(hours_ago)
    .execute(persist.pool())
    .await?;
    Ok(())
}

async fn stored_errors(persist: &PersistHandle) -> anyhow::Result<Vec<Option<String>>> {
    Ok(
        sqlx::query_scalar("SELECT error FROM decisions.local_answers ORDER BY id")
            .fetch_all(persist.pool())
            .await?,
    )
}

fn at(url: String) -> LocalAnswerSettings {
    LocalAnswerSettings {
        url,
        ..LocalAnswerSettings::of_rows(&Default::default())
    }
}

#[tokio::test]
async fn a_refused_connection_stores_nothing_and_a_400_stores_the_error() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    seed_turn(&persist, "no, the other one", 1).await?;
    let port_nobody_listens_on = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        listener.local_addr()?.port()
    };
    let stopped = at(format!("http://127.0.0.1:{port_nobody_listens_on}"));
    let mut asker = Asker::new(client()?, stopped);
    let pass = asker.run_pass(&persist).await;
    assert_eq!((pass.answered, pass.unusable), (0, 0));
    assert!(pass.error.is_some());
    assert!(stored_errors(&persist).await?.is_empty());
    assert_eq!(
        asker.failing, None,
        "a stopped server is not the turn's fault"
    );
    let soon = Instant::now() + Duration::from_secs(60);
    assert!(
        asker.breaker.should_skip(soon),
        "the next tick leaves the server alone"
    );

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_string("no such model"))
        .expect(1)
        .mount(&server)
        .await;
    asker.follow(at(server.uri()));
    assert!(
        !asker.breaker.should_skip(Instant::now()),
        "changed settings are tried at once"
    );
    let pass = asker.run_pass(&persist).await;
    assert_eq!((pass.answered, pass.unusable, pass.error), (0, 1, None));
    let again = asker.run_pass(&persist).await;
    assert_eq!(again.unusable, 0, "a turn with an error is not asked again");
    assert_eq!(
        stored_errors(&persist).await?,
        [Some("HTTP 400: no such model".to_owned())]
    );
    server.verify().await;

    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn another_models_reply_is_not_stored_and_a_turn_that_fails_three_times_is_passed_over()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    seed_turn(&persist, "no, the other one", 1).await?;
    let server = MockServer::start().await;
    Mock::given(body_string_contains("a turn the server fails on"))
        .respond_with(ResponseTemplate::new(500))
        .expect(3)
        .with_priority(1)
        .mount(&server)
        .await;
    let top = json!([{"token": "yes", "logprob": -0.1}]);
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "model": "small-1",
            "choices": [{"logprobs": {"content": [{"top_logprobs": top}]}}],
        })))
        .mount(&server)
        .await;
    let named = |model: &str| LocalAnswerSettings {
        model: model.to_owned(),
        ..at(server.uri())
    };

    let mut asker = Asker::new(client()?, named("small-2"));
    let other = asker.run_pass(&persist).await;
    assert_eq!(
        other.error.as_deref(),
        Some("the local model's server runs small-1, and local_answers.model is set to small-2")
    );
    assert!(stored_errors(&persist).await?.is_empty());
    assert_eq!(asker.failing, None);

    seed_turn(&persist, "a turn the server fails on", 2).await?;
    asker.follow(named("small-1"));
    for _ in 0..2 {
        let pass = asker.run_pass(&persist).await;
        assert_eq!((pass.answered, pass.unusable), (0, 0));
        assert!(pass.error.is_some());
    }
    let third = asker.run_pass(&persist).await;
    assert_eq!((third.answered, third.unusable, third.error), (1, 1, None));
    let stored = stored_errors(&persist).await?;
    assert_eq!(stored.len(), 2);
    let given_up = stored[0].as_deref().unwrap_or_default();
    assert!(
        given_up.starts_with("failed 3 times in a row"),
        "{given_up}"
    );
    assert_eq!(stored[1], None);

    persist.pool().close().await;
    db.cleanup().await
}
