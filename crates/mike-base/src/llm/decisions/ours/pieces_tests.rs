use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::local::LocalModel;
use super::routes::Lane;
use crate::llm::decisions::{DecisionRequest, NoulCriteria, Question};
use crate::settings::SettingsOverlay;

#[tokio::test]
async fn long_facts_are_read_in_pieces_unless_somebody_waits() {
    let done = Question::Noul {
        instructions: "Is it done?".to_owned(),
        criteria: NoulCriteria {
            yes: "yes".to_owned(),
            no: "no".to_owned(),
        },
    };
    let request = DecisionRequest {
        model: "local/small-1".to_owned(),
        state: json!("a".repeat(4_000)),
        questions: BTreeMap::from([("q".to_owned(), done)]),
    };
    let answers = json!({"model": "small-1", "answers": {"q": {"noul": 0.75}}});
    for (lane, requests) in [(Lane::Waited, 1), (Lane::Soon, 3), (Lane::Background, 3)] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/systemone"))
            .respond_with(ResponseTemplate::new(200).set_body_json(&answers))
            .mount(&server)
            .await;
        let model = LocalModel::of(&SettingsOverlay {
            decisions_local_url: server.uri(),
            decisions_local_model: "small-1".to_owned(),
            ..SettingsOverlay::default()
        });
        let (_, call, result) = model
            .answer("p", &request, lane, Duration::from_secs(10))
            .await;
        assert_eq!(result.ok().and_then(|r| r.noul("q")), Some(0.75));
        let usage = call.usage.unwrap_or_default();
        assert_eq!(usage["parts_ms"]["requests"], json!(requests), "{lane:?}");
    }
}
