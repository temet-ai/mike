use mike_mcp::caller_filled_fields;
use mike_mcp::tools::all_tools;
use serde_json::Value;

const FIELDS: [&str; 2] = ["session_id", "from"];
const OWN_ID_PHRASES: [&str; 5] = [
    "your own session",
    "calling session",
    "caller session",
    "trusted mcp caller",
    "session writing this",
];

fn names_caller(description: &str) -> bool {
    let description = description.to_lowercase();
    OWN_ID_PHRASES
        .iter()
        .any(|phrase| description.contains(phrase))
}

#[test]
fn every_optional_caller_id_field_is_filled_from_the_caller() {
    let mut missing = Vec::new();
    for tool in all_tools() {
        let schema = Value::Object((*tool.input_schema).clone());
        let required: Vec<&str> = schema
            .get("required")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
            continue;
        };
        let filled = caller_filled_fields(tool.name.as_ref());
        for field in FIELDS {
            let Some(property) = properties.get(field) else {
                continue;
            };
            let description = property
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if required.contains(&field) || !names_caller(description) || filled.contains(&field) {
                continue;
            }
            missing.push(format!("{} `{field}`: {description}", tool.name));
        }
    }
    assert!(
        missing.is_empty(),
        "these tools describe an optional field as the caller's own session id, but \
         supply_defaults (crates/mike-mcp/src/caller.rs) does not fill it, so the field stays \
         empty when the model omits it. Add the tool to SESSION_TAGGED_TOOLS, \
         CALLER_IDENTIFIED_TOOLS or required_field, or reword the description:\n{}",
        missing.join("\n")
    );
}
