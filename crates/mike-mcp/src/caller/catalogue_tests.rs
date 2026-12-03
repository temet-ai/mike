use super::*;
use crate::tools::all_tools;
use serde_json::json;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

const SESSION: &str = "00000000-0000-4000-8000-000000000001";
const CALLER_PROJECT: &str = "/caller/project";

const WORDS_FOR_THE_CALLERS_OWN_ID: [&str; 8] = [
    "your own session",
    "your session",
    "your mike session",
    "trusted caller",
    "trusted mcp caller",
    "calling session",
    "passes its own",
    "claude_code_session_id",
];

fn own_id_fields() -> Vec<(String, String)> {
    let mut fields = Vec::new();
    for tool in all_tools() {
        let schema = &tool.input_schema;
        let required = schema
            .get("required")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
            continue;
        };
        for (field, property) in properties {
            let is_string = property.get("type").and_then(Value::as_str) == Some("string");
            let description = property
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_lowercase();
            let own = WORDS_FOR_THE_CALLERS_OWN_ID
                .iter()
                .any(|words| description.contains(words));
            if is_string && own && !required.iter().any(|name| name == field) {
                fields.push((tool.name.to_string(), field.clone()));
            }
        }
    }
    fields
}

async fn caller_session_server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"summary": {"id": SESSION, "project": CALLER_PROJECT}})),
        )
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn every_field_described_as_the_callers_own_id_is_filled_in() -> anyhow::Result<()> {
    let server = caller_session_server().await;
    let client = InspectClient::new(server.uri());
    let fields = own_id_fields();
    assert!(
        fields.iter().any(|(tool, _)| tool == "what_changed"),
        "the catalogue walk found no own-id fields; WORDS_FOR_THE_CALLERS_OWN_ID no longer \
         matches the schemas"
    );
    let mut missing = Vec::new();
    for (tool, field) in fields {
        let supplied = supply_defaults(&client, &tool, Some(Map::new()), Some(SESSION)).await?;
        let filled = supplied
            .as_ref()
            .and_then(|arguments| arguments.get(&field));
        if filled != Some(&json!(SESSION)) && filled != Some(&json!(CALLER_PROJECT)) {
            missing.push(format!("{tool}.{field}"));
        }
    }
    assert!(
        missing.is_empty(),
        "these optional fields are described as the caller's own session id or project, but \
         caller::supply_defaults does not fill them from the trusted caller session: {missing:?}. \
         Add the tool to the lists in crates/mike-mcp/src/caller.rs, or reword the description \
         if the field is not the caller's own."
    );
    Ok(())
}
