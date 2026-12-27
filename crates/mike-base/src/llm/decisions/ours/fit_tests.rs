use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::json;
use wiremock::matchers::{any, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::local::LocalModel;
use super::super::routes::Lane;
use super::refuse_to_cut;
use crate::llm::LlmError;
use crate::llm::decisions::asked::settled;
use crate::llm::decisions::point::noul;
use crate::llm::decisions::{DecisionRequest, DecisionResponse, schema_error};
use crate::settings::SettingsOverlay;

async fn sent_for(
    server: &MockServer,
    point: &str,
    message: &str,
) -> (Result<DecisionResponse, String>, Vec<String>) {
    let model = LocalModel::of(&SettingsOverlay {
        decisions_local_url: server.uri(),
        decisions_local_model: "small-1".to_owned(),
        ..SettingsOverlay::default()
    });
    let request = DecisionRequest {
        model: "local/small-1".to_owned(),
        state: json!({ "exchanges": [{ "from": "operator", "message": message }] }),
        questions: BTreeMap::from([("done".to_owned(), noul("Is it done?", "Yes.", "No."))]),
    };
    let (_, call, result) = model
        .answer(point, &request, Lane::Background, Duration::from_secs(5))
        .await;
    let sent = server.received_requests().await.unwrap_or_default();
    let bodies = sent
        .iter()
        .map(|request| String::from_utf8_lossy(&request.body).into_owned())
        .collect();
    let why = call.error.unwrap_or_default();
    (result.map_err(|_| why), bodies)
}

async fn refuses(server: &MockServer, why: &str) {
    server.reset().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(400).set_body_string(why))
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_judge_reads_the_whole_exchange_or_nothing() {
    let server = MockServer::start().await;
    for point in ["turn_judge", "correction_classifier"] {
        refuses(&server, "too large to process").await;
        let (answer, sent) = sent_for(&server, point, &"a".repeat(30_000)).await;
        assert!(answer.is_err());
        assert!(
            sent.is_empty(),
            "nothing is sent of what cannot be read whole"
        );
        let (answer, sent) = sent_for(&server, point, &"a".repeat(4_000)).await;
        assert!(answer.is_err());
        assert_eq!(sent.len(), 1, "no second try with a shorter text");
        assert!(sent[0].contains(&"a".repeat(4_000)));
    }
}

#[tokio::test]
async fn a_long_session_or_turn_is_sent_whole_or_refused_with_its_length() {
    let server = MockServer::start().await;
    for point in ["session_judge", "turn_judge"] {
        server.reset().await;
        let read = json!({ "model": "small-1", "answers": { "done": { "noul": 0.9 } } });
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200).set_body_json(read))
            .mount(&server)
            .await;
        let whole = "a".repeat(27_000);
        let (answer, sent) = sent_for(&server, point, &whole).await;
        assert_eq!(answer.ok().and_then(|said| said.noul("done")), Some(0.9));
        assert!(sent.len() == 1 && sent[0].contains(&whole), "{point}");

        server.reset().await;
        let (answer, sent) = sent_for(&server, point, &"a".repeat(30_000)).await;
        let why = answer.err().unwrap_or_default();
        assert!(why.contains("characters") && why.contains("28000"), "{why}");
        assert!(sent.is_empty(), "a part of it is never sent: {point}");
    }
}

#[test]
fn only_a_text_longer_than_the_model_reads_never_fits() {
    let long = json!({ "message": "a".repeat(30_000) });
    let refused = refuse_to_cut("turn_judge", &long, 28_000);
    let said = |why: &str| {
        schema_error(format!(
            "the local model refused the question (HTTP 400): {why}"
        ))
    };
    let too_long = "request (5011 tokens) exceeds the available context size (4096 tokens)";
    let errors = [
        (refused.err(), true),
        (Some(said(too_long)), true),
        (Some(said("Context size has been exceeded.")), false),
        (Some(said("no such question type")), false),
        (Some(LlmError::Http { status: 503 }), false),
        (Some(LlmError::Timeout), false),
    ];
    for (error, never) in errors {
        let why = format!("{error:?}");
        let asked = error.map(|error| settled(1, None, Err(error)));
        assert_eq!(asked.map(|asked| asked.never_fits), Some(never), "{why}");
    }
}

#[tokio::test]
async fn a_session_the_model_refuses_is_not_shortened_and_says_what_the_model_said() {
    let server = MockServer::start().await;
    let session = "a".repeat(20_000);
    let too_long = "request (5011 tokens) exceeds the available context size (4096 tokens)";
    refuses(&server, too_long).await;
    let (answer, sent) = sent_for(&server, "session_judge", &session).await;
    assert!(answer.is_err_and(|why| why.contains(too_long)));
    assert_eq!(sent.len(), 1);

    server.reset().await;
    Mock::given(path("/v1/systemone"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_string(too_long))
        .mount(&server)
        .await;
    let (answer, sent) = sent_for(&server, "session_judge", &session).await;
    assert!(answer.is_err_and(|why| why.contains(too_long)));
    assert_eq!(sent.len(), 2, "one sheet and one chat");
    assert!(sent.iter().all(|body| body.contains(&session)));
}
