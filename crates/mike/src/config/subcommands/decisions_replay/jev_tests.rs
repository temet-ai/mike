use std::collections::BTreeMap;

use serde_json::json;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

use super::super::labelled_db_tests::{captured, leave_out};
use super::*;
use crate::llm::decisions::point::noul;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

const POINT: &str = "turn_judge";

fn served_at(url: &str) -> SettingsOverlay {
    SettingsOverlay {
        decisions_local_url: url.to_owned(),
        ..SettingsOverlay::default()
    }
}

#[tokio::test]
async fn a_replay_starts_only_with_a_model_on_this_machine() {
    for here in ["http://127.0.0.1:11437", "http://localhost:1"] {
        assert!(on_this_machine(POINT, &served_at(here)).await.is_ok());
    }
    for elsewhere in ["http://192.0.2.7:11437", "https://no-such-host.invalid"] {
        let refused = on_this_machine(POINT, &served_at(elsewhere)).await;
        let why = refused.err().map(|error| error.to_string());
        let why = why.unwrap_or_default();
        assert!(why.contains("not on this machine"), "{elsewhere}: {why}");
        assert!(!why.contains(elsewhere), "{why}");
    }
}

#[tokio::test]
async fn nothing_is_sent_about_a_session_that_was_left_out_after_the_run_began()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = MockServer::start().await;
    Mock::given(matchers::any())
        .respond_with(ResponseTemplate::new(400))
        .mount(&server)
        .await;
    let calls = async || server.received_requests().await.map_or(0, |all| all.len());
    let jev = LiveJev {
        ours: on_this_machine(POINT, &served_at(&server.uri())).await?,
        persist: persist.clone(),
    };
    let request = DecisionRequest {
        model: jev.model().to_owned(),
        state: json!({"said": "a plan"}),
        questions: BTreeMap::from([("agrees".to_owned(), noul("Does he agree?", "yes", "no"))]),
    };
    let project = seed_project(persist.pool(), "/work/replay").await?;
    let session = captured(&persist, project).await?.session;

    jev.ask(Source::Session(session), &request).await;
    let sent = calls().await;
    assert!(sent > 0, "a session that may be read is sent");
    leave_out(&persist, session, Some(7)).await?;
    for source in [Source::Session(session), Source::Record(1)] {
        let reply = jev.ask(source, &request).await;
        assert!(matches!(reply, Reply::Failed(why) if why == LEFT_OUT));
    }
    assert_eq!(calls().await, sent);
    persist.pool().close().await;
    db.cleanup().await
}
