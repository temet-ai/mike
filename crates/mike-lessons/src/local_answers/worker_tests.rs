use std::time::{Duration, Instant};

use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{breaker, on_the_named_machine, run_pass};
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

async fn seed_turn(persist: &PersistHandle) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.records
             (point, mode, question_set, question_set_hash, model_requested, state, questions,
              request_body, outcome, applied)
         VALUES ('turn_judge', 'on', 'test_v1', 'h', 'typesafe/jev-1.14',
                 '{\"operator_request\": \"Fix the tab\", \"assistant_turn_end\": \"Done.\",
                   \"operator_next_message\": \"no, the other one\"}',
                 '{}', '{}', 'ok', 'sent')",
    )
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
    seed_turn(&persist).await?;
    let http = client()?;

    let port_nobody_listens_on = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        listener.local_addr()?.port()
    };
    let stopped = at(format!("http://127.0.0.1:{port_nobody_listens_on}"));
    let mut gate = breaker();
    let pass = run_pass(&persist, &http, &stopped, &mut gate).await;
    assert_eq!((pass.answered, pass.unusable), (0, 0));
    assert!(pass.error.is_some());
    assert!(stored_errors(&persist).await?.is_empty());
    let soon = Instant::now() + Duration::from_secs(60);
    assert!(
        gate.should_skip(soon),
        "the next tick leaves the server alone"
    );

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_string("no such model"))
        .expect(1)
        .mount(&server)
        .await;
    let refusing = at(server.uri());
    let pass = run_pass(&persist, &http, &refusing, &mut gate).await;
    assert_eq!((pass.answered, pass.unusable, pass.error), (0, 1, None));
    let again = run_pass(&persist, &http, &refusing, &mut gate).await;
    assert_eq!(again.unusable, 0, "a turn with an error is not asked again");
    assert_eq!(
        stored_errors(&persist).await?,
        [Some("HTTP 400: no such model".to_owned())]
    );
    server.verify().await;

    persist.pool().close().await;
    db.cleanup().await
}
