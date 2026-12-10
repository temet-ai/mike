use rmcp::model::ErrorData;
use serde_json::{Map, Value};

use crate::client::InspectClient;

pub(crate) mod codex;
pub(crate) mod retrospective;

#[derive(Clone, Copy)]
pub(crate) enum CallerSession<'a> {
    Codex(&'a str),
    Process(&'a str),
}

const SESSION_TAGGED_TOOLS: [&str; 8] = [
    "what_changed",
    "wait_for",
    "get_fleet",
    "work_thread_checkpoint",
    "work_thread_add_entry",
    "search_project_knowledge",
    "recall_similar_turns",
    "recall_project_context",
];

const CALLER_IDENTIFIED_TOOLS: [&str; 2] = ["find_text", "search_session_content"];

const NO_PROJECT: &str = "(no project)";

pub(crate) async fn supply_defaults(
    client: &InspectClient,
    name: &str,
    arguments: Option<Map<String, Value>>,
    session: Option<&str>,
) -> Result<Option<Map<String, Value>>, ErrorData> {
    let arguments = supply_required(client, name, arguments, session).await?;
    Ok(supply_writing_session(name, arguments, session))
}

fn supply_writing_session(
    name: &str,
    arguments: Option<Map<String, Value>>,
    session: Option<&str>,
) -> Option<Map<String, Value>> {
    let Some(mut arguments) = arguments else {
        return arguments;
    };
    let named = arguments.contains_key("session_id") || arguments.contains_key("session_uuid");
    if let Some(session) = session
        .filter(|value| SESSION_TAGGED_TOOLS.contains(&name) && !named && is_session_uuid(value))
    {
        arguments.insert("session_id".to_string(), Value::String(session.to_string()));
    }
    supply_caller_identity(name, Some(arguments), session)
}

fn supply_caller_identity(
    name: &str,
    arguments: Option<Map<String, Value>>,
    session: Option<&str>,
) -> Option<Map<String, Value>> {
    let mut arguments = arguments?;
    if let Some(session) =
        session.filter(|value| CALLER_IDENTIFIED_TOOLS.contains(&name) && is_session_uuid(value))
    {
        arguments.insert(
            "caller_session_id".to_string(),
            Value::String(session.to_string()),
        );
    }
    supply_author(name, &mut arguments, session);
    Some(arguments)
}

fn supply_author(name: &str, arguments: &mut Map<String, Value>, session: Option<&str>) {
    let creating = !arguments.contains_key("fleet");
    if let Some(session) =
        session.filter(|value| name == "define_fleet" && creating && is_session_uuid(value))
    {
        arguments
            .entry("created_by".to_string())
            .or_insert_with(|| Value::String(session.to_string()));
    }
}

fn required_field(name: &str) -> Option<&'static str> {
    let field = match name {
        "ask" | "answer" | "decline" => "from",
        "write_session_note"
        | "get_session_messages"
        | "get_session_threads"
        | "ack_session_message"
        | "verify_session_message"
        | "verify_message_read"
        | "workspace_heartbeat" => "session_id",
        "work_thread_list"
        | "work_thread_get"
        | "work_thread_checkpoint"
        | "work_thread_add_entry"
        | "get_fleet_graph" => "project",
        "get_workspace_roster" => "project_path",
        _ => return None,
    };
    Some(field)
}

pub fn caller_filled_fields(name: &str) -> Vec<&'static str> {
    let mut fields = Vec::new();
    if SESSION_TAGGED_TOOLS.contains(&name) {
        fields.push("session_id");
    }
    if CALLER_IDENTIFIED_TOOLS.contains(&name) {
        fields.push("caller_session_id");
    }
    if name == "define_fleet" {
        fields.push("created_by");
    }
    fields.extend(required_field(name));
    fields
}

async fn supply_required(
    client: &InspectClient,
    name: &str,
    arguments: Option<Map<String, Value>>,
    session: Option<&str>,
) -> Result<Option<Map<String, Value>>, ErrorData> {
    let Some(field) = required_field(name) else {
        return Ok(arguments);
    };
    let mut arguments = arguments.unwrap_or_default();
    if arguments.contains_key(field) {
        return Ok(Some(arguments));
    }
    let session = session
        .filter(|value| is_session_uuid(value))
        .ok_or_else(|| {
            ErrorData::invalid_params(
                format!(
                    "{name} requires `{field}` when trusted caller context is unavailable. \
                 Pass it explicitly, enable Mike observation for this Codex thread, or launch \
                 mike-mcp with a valid CLAUDE_CODE_SESSION_ID (or MIKE_SESSION_ID), for example \
                 00000000-0000-4000-8000-000000000001."
                ),
                None,
            )
        })?;
    let value = if field == "project" || field == "project_path" {
        caller_project(client, name, session).await?
    } else {
        session.to_string()
    };
    arguments.insert(field.to_string(), Value::String(value));
    Ok(Some(arguments))
}

fn is_session_uuid(value: &str) -> bool {
    value.len() == 36
        && value.char_indices().all(|(index, character)| match index {
            8 | 13 | 18 | 23 => character == '-',
            _ => character.is_ascii_hexdigit(),
        })
}

async fn caller_project(
    client: &InspectClient,
    name: &str,
    session: &str,
) -> Result<String, ErrorData> {
    let detail = client
        .get_session(session, None, Some(1), None)
        .await
        .map_err(crate::error::McpError::into_rmcp)?;
    if !detail
        .pointer("/summary/id")
        .and_then(Value::as_str)
        .is_some_and(|id| id.eq_ignore_ascii_case(session))
    {
        return Err(ErrorData::invalid_params(
            format!(
                "{name} could not verify the caller's session summary; pass `project` explicitly."
            ),
            None,
        ));
    }
    let text = |pointer: &str| {
        detail
            .pointer(pointer)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    text("/summary/project")
        .filter(|project| *project != NO_PROJECT)
        .or_else(|| text("/summary/cwd").filter(|cwd| cwd.starts_with('/')))
        .map(str::to_string)
        .ok_or_else(|| {
            ErrorData::invalid_params(
                format!(
                    "{name} could not resolve the caller's project; pass `project` \
                     explicitly as a project UUID or unambiguous registered path."
                ),
                None,
            )
        })
}

#[cfg(test)]
mod author_tests;
#[cfg(test)]
mod cwd_tests;
#[cfg(test)]
mod detail_tests;
#[cfg(test)]
mod order_tests;
#[cfg(test)]
mod own_turn_tests;
#[cfg(test)]
mod tests;
