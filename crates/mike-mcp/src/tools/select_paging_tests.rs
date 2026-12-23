use serde_json::{Map, Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::dispatch::call_tool;
use crate::client::InspectClient;

fn select(pointer: &str) -> Map<String, Value> {
    Map::from_iter([("select".to_owned(), json!([pointer]))])
}

#[tokio::test]
async fn select_on_a_page_that_is_not_the_last_keeps_the_cursor_and_the_window_note()
-> anyhow::Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/requests"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-window-note", "last 7 days only")
                .insert_header("x-next-cursor", "c2")
                .set_body_json(json!([{"id": 1, "path": "/v1/messages"}])),
        )
        .mount(&server)
        .await;
    let client = InspectClient::new(server.uri());

    let result = call_tool(&client, "list_requests", Some(select("/requests/*/id")))
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;

    let shown = result
        .structured_content
        .ok_or_else(|| anyhow::anyhow!("no structured content"))?;
    assert_eq!(shown["requests"], json!([{"id": 1}]));
    assert_eq!(
        shown["next_cursor"], "c2",
        "a partial page looks whole: {shown}"
    );
    assert_eq!(shown["window_note"], "last 7 days only");
    Ok(())
}
