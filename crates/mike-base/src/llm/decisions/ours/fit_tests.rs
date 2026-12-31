use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use wiremock::matchers::{any, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::local::LocalModel;
use super::super::routes::Lane;
use crate::llm::decisions::point::noul;
use crate::llm::decisions::{DecisionRequest, DecisionResponse};
use crate::settings::SettingsOverlay;

const LIMITS: [(&str, usize, usize); 3] = [
    ("session_judge", 28_000, 14_000),
    ("turn_judge", 28_000, 14_000),
    ("correction_classifier", 8_000, 5_000),
];
const SHORT: &str = "why are you rerunning the tests";
const TOO_LONG: &str = "request (5011 tokens) exceeds the available context size (4096 tokens)";

async fn sent_for(
    server: &MockServer,
    point: &str,
) -> (Result<DecisionResponse, String>, Vec<Value>) {
    let model = LocalModel::of(&SettingsOverlay {
        decisions_local_url: server.uri(),
        decisions_local_model: "small-1".to_owned(),
        ..SettingsOverlay::default()
    });
    let request = DecisionRequest {
        model: "local/small-1".to_owned(),
        state: json!({ "message": SHORT, "opening": "a".repeat(60_000) }),
        questions: BTreeMap::from([("done".to_owned(), noul("Is it done?", "Yes.", "No."))]),
    };
    let (_, call, result) = model
        .answer(point, &request, Lane::Waited, Duration::from_secs(5))
        .await;
    let sent = server.received_requests().await.unwrap_or_default();
    let bodies = sent
        .iter()
        .filter(|request| request.method == "POST")
        .map(|request| request.body_json().unwrap_or_default())
        .collect();
    let why = call.error.unwrap_or_default();
    (result.map_err(|_| why), bodies)
}

fn state_of(sent: &Value) -> &str {
    sent["state"].as_str().unwrap_or_default()
}

async fn reads_at_most(server: &MockServer, chars: usize) {
    server.reset().await;
    Mock::given(path("/v1/systemone"))
        .respond_with(move |request: &wiremock::Request| {
            let sent: Value = request.body_json().unwrap_or_default();
            if state_of(&sent).chars().count() > chars {
                return ResponseTemplate::new(400).set_body_string(TOO_LONG);
            }
            let read = json!({ "model": "small-1", "answers": { "done": { "noul": 0.9 } } });
            ResponseTemplate::new(200).set_body_json(read)
        })
        .mount(server)
        .await;
}

fn is_cut_to(sent: &Value, chars: usize) -> bool {
    let state = state_of(sent);
    let long = state.chars().count();
    long <= chars && long > chars / 2 && state.contains(SHORT) && state.contains(super::CUT)
}

#[tokio::test]
async fn a_text_over_the_limit_is_cut_and_answered_with_its_short_fields_whole() {
    let server = MockServer::start().await;
    for (point, first, _) in LIMITS {
        reads_at_most(&server, first).await;
        let (answer, sent) = sent_for(&server, point).await;
        assert_eq!(answer.ok().and_then(|said| said.noul("done")), Some(0.9));
        assert_eq!(sent.len(), 1, "{point}");
        assert!(is_cut_to(&sent[0], first), "{point}");
    }
}

#[tokio::test]
async fn the_shorter_limit_is_tried_when_the_server_reads_less() {
    let server = MockServer::start().await;
    for (point, first, second) in LIMITS {
        reads_at_most(&server, second).await;
        let (answer, sent) = sent_for(&server, point).await;
        assert_eq!(answer.ok().and_then(|said| said.noul("done")), Some(0.9));
        assert_eq!(sent.len(), 2, "{point}");
        assert!(is_cut_to(&sent[0], first), "{point}");
        assert!(is_cut_to(&sent[1], second), "{point}");
    }
}

#[tokio::test]
async fn a_text_too_long_at_every_limit_says_what_the_server_said() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(400).set_body_string(TOO_LONG))
        .mount(&server)
        .await;
    let (answer, sent) = sent_for(&server, "session_judge").await;
    assert!(answer.is_err_and(|why| why.contains(TOO_LONG)));
    assert_eq!(sent.len(), 2);
}
