use rmcp::ServiceExt;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

#[derive(Clone)]
struct Quiet;

impl rmcp::ServerHandler for Quiet {}

fn answer(messages: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"messages": messages}))
}

async fn claim_ids(mock: &MockServer) -> anyhow::Result<Vec<Value>> {
    let requests = mock
        .received_requests()
        .await
        .ok_or_else(|| anyhow::anyhow!("requests were not recorded"))?;
    requests
        .iter()
        .map(|request| Ok(request.body_json::<Value>()?["claim_id"].clone()))
        .collect()
}

#[tokio::test]
async fn a_claim_that_got_no_answer_is_repeated_under_the_same_id_until_it_does()
-> anyhow::Result<()> {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(502))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .respond_with(answer(
            json!([{"message_uuid": "m-1", "envelope": "hello"}]),
        ))
        .up_to_n_times(1)
        .with_priority(2)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .respond_with(answer(json!([])))
        .with_priority(3)
        .mount(&mock)
        .await;
    let (client_side, server_side) = tokio::io::duplex(1 << 16);
    let serving = tokio::spawn(Quiet.serve(server_side));
    let (read, mut write) = tokio::io::split(client_side);
    for message in [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "channel-test", "version": "1"}
        }}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    ] {
        write.write_all(format!("{message}\n").as_bytes()).await?;
    }
    let service = serving.await??;
    let client = InspectClient::new(mock.uri());
    let mut state = PollState::default();
    let mut delivery = Delivery {
        inbox: None,
        channel: true,
    };
    for _ in 0..3 {
        poll_once(service.peer(), &client, "s-1", &mut state, &mut delivery).await;
    }

    let ids = claim_ids(&mock).await?;
    assert_eq!(ids.len(), 3);
    assert!(ids[0].is_string(), "the claim has no id: {ids:?}");
    assert_eq!(ids[0], ids[1], "the unanswered claim was not repeated");
    assert_ne!(ids[1], ids[2], "an answered claim was repeated");
    let mut lines = BufReader::new(read).lines();
    let pushed = loop {
        let line = lines
            .next_line()
            .await?
            .ok_or_else(|| anyhow::anyhow!("the server closed before pushing"))?;
        let sent: Value = serde_json::from_str(&line)?;
        if sent["method"] == CHANNEL_NOTIFICATION_METHOD {
            break sent;
        }
    };
    assert_eq!(pushed["params"]["content"], "hello");
    Ok(())
}
