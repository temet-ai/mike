use serde_json::Value;

use super::catalogue;

pub fn declared_tool_values() -> Vec<Value> {
    catalogue()
        .iter()
        .map(|tool| {
            serde_json::json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": (tool.input_schema)(),
            })
        })
        .collect()
}
