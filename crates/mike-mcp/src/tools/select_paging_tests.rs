use serde_json::{Map, Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::dispatch::call_tool;
use super::envelope::{apply_projection, wrap_success};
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

async fn tool_errors_page(next: Value) -> anyhow::Result<Value> {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "errors": [{"request_id": 1, "tool_name": "Bash"}],
            "next_cursor": next,
        })))
        .mount(&server)
        .await;
    let client = InspectClient::new(server.uri());
    let picked = select("/tool_errors/errors/*/request_id");
    call_tool(&client, "list_tool_errors", Some(picked))
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?
        .structured_content
        .ok_or_else(|| anyhow::anyhow!("no structured content"))
}

#[tokio::test]
async fn select_on_a_list_that_pages_in_its_body_keeps_the_cursor_until_the_last_page()
-> anyhow::Result<()> {
    let first = tool_errors_page(json!("c2")).await?;
    assert_eq!(
        first["tool_errors"],
        json!({"errors": [{"request_id": 1}], "next_cursor": "c2"})
    );
    let last = tool_errors_page(Value::Null).await?;
    assert_eq!(
        last["tool_errors"],
        json!({"errors": [{"request_id": 1}]}),
        "{last}"
    );
    Ok(())
}

fn selected(name: &str, body: Value, pointer: &str) -> Option<Value> {
    let full = wrap_success(name, body);
    let mut shown = apply_projection(full, &[pointer.to_owned()]).structured_content?;
    shown.as_object_mut()?.remove("select_applied");
    Some(shown)
}

#[test]
fn select_on_every_way_a_list_says_there_is_more_keeps_that_and_drops_it_on_the_last_page() {
    let row = json!([{"id": 1, "text": "x"}]);
    for (field, more, last) in [
        ("next_cursor", json!("c2"), Value::Null),
        ("next_offset", json!(20), Value::Null),
        ("next_before", json!(7), Value::Null),
        ("next_before_id", json!(7), Value::Null),
        ("history_next_before_ord", json!(4), Value::Null),
        ("has_more", json!(true), json!(false)),
        ("more", json!(true), json!(false)),
    ] {
        assert_eq!(
            selected("list", json!({"rows": row, field: more}), "/list/rows/*/id"),
            Some(json!({"list": {"rows": [{"id": 1}], field: more}})),
        );
        assert_eq!(
            selected("list", json!({"rows": row, field: last}), "/list/rows/*/id"),
            Some(json!({"list": {"rows": [{"id": 1}]}})),
            "{field}"
        );
    }
}

#[test]
fn select_inside_one_section_of_a_dossier_keeps_the_offset_of_that_section_only() {
    let section = json!({"total": 600, "next_offset": 500, "items": [{"id": 1, "text": "x"}]});
    let body = json!({"view": {"stream": section, "turns": section}});
    assert_eq!(
        selected("dossier", body, "/dossier/view/stream/items/*/id"),
        Some(json!({"dossier": {"view": {"stream": {"items": [{"id": 1}], "next_offset": 500}}}})),
    );
}

#[test]
fn select_on_an_empty_list_still_says_that_only_the_last_day_was_searched() {
    let body = json!({"matches": [], "scan_complete": true, "window_note": "the last day"});
    let shown = selected("find", body, "/find/matches/*/request_id").unwrap_or_default();
    assert_eq!(
        shown["find"],
        json!({"window_note": "the last day"}),
        "{shown}"
    );
    let whole = json!({"matches": [], "scan_complete": true, "window_note": null});
    let shown = selected("find", whole, "/find/matches/*/request_id").unwrap_or_default();
    assert_eq!(shown.get("find"), None, "{shown}");
}
