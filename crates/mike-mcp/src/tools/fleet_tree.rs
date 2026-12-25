use std::borrow::Cow;

use rmcp::model::{CallToolResult, ErrorData as RmcpError, Tool};
use serde::Deserialize;
use serde_json::{Map, Value, json};

mod commit;

use super::{object_schema, parse_args_required, wrap_success};
use crate::client::InspectClient;
use crate::error::McpError;

pub const TOOL_LIST_FLEET_CHANGES: &str = "list_fleet_changes";
pub const TOOL_LIST_FLEET_RESULTS: &str = "list_fleet_results";
pub const TOOL_FLEET_COMMIT: &str = "fleet_commit";
pub const FLEET_TREE_TOOL_NAMES: &[&str] = &[
    TOOL_LIST_FLEET_CHANGES,
    TOOL_LIST_FLEET_RESULTS,
    TOOL_FLEET_COMMIT,
];

pub fn fleet_tree_tools() -> Vec<Tool> {
    vec![changes_tool(), results_tool(), commit::tool()]
}

pub fn owns(name: &str) -> bool {
    FLEET_TREE_TOOL_NAMES.contains(&name)
}

fn fleet_property() -> (&'static str, Value) {
    (
        "fleet",
        json!({"type": "string", "description": "The fleet id or slug (get_fleet)."}),
    )
}

fn changes_tool() -> Tool {
    let schema = object_schema(
        vec![
            fleet_property(),
            (
                "since",
                json!({"type": "string", "description": "Only changes seen at or after this UTC time (RFC 3339). Default: the last six hours."}),
            ),
            (
                "path",
                json!({"type": "string", "description": "Only paths starting with this text, relative to the repository."}),
            ),
            (
                "limit",
                json!({"type": "integer", "description": "How many changes, newest first. Default 100, at most 1000."}),
            ),
        ],
        &["fleet"],
    );
    Tool::new(
        Cow::Borrowed(TOOL_LIST_FLEET_CHANGES),
        Cow::Borrowed(
            "List the changes in a running fleet's checkout, newest first, whatever made them. \
             Read-only. Each change: the path; whether it was added, modified or deleted; the \
             content hash; when it was seen; the proven author seat, or unknown attribution with \
             inferred candidates; the owning task and owner_seat separately; and an outside-task \
             note only for proven writes. `watching` is true while the checkout is being read. \
             Returns `{changes: {...}}`; `select` roots at `/changes`.",
        ),
        schema,
    )
}

fn results_tool() -> Tool {
    let schema = object_schema(
        vec![
            fleet_property(),
            (
                "command",
                json!({"type": "string", "description": "Only shell commands containing this text, for example `cx check` or `nextest`."}),
            ),
            (
                "paths",
                json!({"type": "string", "description": "Comma-separated path prefixes to display in changed_since. Does not prove dependencies or restrict invalidation: any checkout change since command start invalidates. Default: show all paths."}),
            ),
            (
                "since",
                json!({"type": "string", "description": "Only commands started at or after this UTC time (RFC 3339). Default: the last six hours."}),
            ),
            (
                "limit",
                json!({"type": "integer", "description": "How many commands, newest first. Default 20, at most 200."}),
            ),
            (
                "offset",
                json!({"type": "integer", "minimum": 0, "description": "Commands to skip, for paging past `limit`. Default 0."}),
            ),
            (
                "command_chars",
                json!({"type": "integer", "minimum": 1, "description": "Show at most this many characters of each command; `command_truncated` marks the ones cut. Default: whole commands. To read one whole, ask again without it, with `command` naming text of that command."}),
            ),
            (
                "include_output",
                json!({"type": "boolean", "description": "true adds output tail, use_id, session, times and tool error flag. For full command/output use list_session_tool_uses with that session, include_results true, and find the use_id. Default false keeps rows lean."}),
            ),
        ],
        &["fleet"],
    );
    Tool::new(
        Cow::Borrowed(TOOL_LIST_FLEET_RESULTS),
        Cow::Borrowed(
            "List captured Bash commands for a current or historical fleet, newest first. \
             Read-only. still_valid is null when reuse is unproven, false after any observed \
             checkout change since command start or in update mode. Raw captures have no verified \
             commit binding or dependency closure; no observed change is not proof of validity. \
             Read validity_provenance and inspect recorded output; tool success is not a test pass. \
             paths filters changed_since only. running means no captured completion; waiting and \
             waiting_seconds describe inferred slot contention, not observed process state. \
             completion_unknown marks an unconfirmed background task. include_output adds the \
             output tail, use_id, session, times and tool error flag, with full command/output \
             available through list_session_tool_uses. Returns `{results: {...}}`; select roots at /results.",
        ),
        schema,
    )
}

#[derive(Debug, Deserialize)]
struct ChangesArgs {
    fleet: String,
    #[serde(default)]
    since: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct ResultsArgs {
    fleet: String,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    paths: Option<String>,
    #[serde(default)]
    since: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
    #[serde(default)]
    offset: Option<u64>,
    #[serde(default)]
    command_chars: Option<u64>,
    #[serde(default)]
    include_output: Option<bool>,
}

fn query(items: Vec<(&'static str, Option<String>)>) -> Vec<(&'static str, String)> {
    items
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect()
}

pub(crate) async fn call_tool(
    client: &InspectClient,
    name: &str,
    arguments: Option<Map<String, Value>>,
) -> Result<CallToolResult, RmcpError> {
    match name {
        TOOL_LIST_FLEET_CHANGES => {
            let args = parse_args_required::<ChangesArgs>(arguments)?;
            let q = query(vec![
                ("since", args.since),
                ("path", args.path),
                ("limit", args.limit.map(|l| l.to_string())),
            ]);
            let value = client
                .get_fleet_changes(&args.fleet, &q)
                .await
                .map_err(McpError::into_rmcp)?;
            Ok(wrap_success("changes", value))
        }
        TOOL_LIST_FLEET_RESULTS => {
            let args = parse_args_required::<ResultsArgs>(arguments)?;
            let q = query(vec![
                ("command", args.command),
                ("paths", args.paths),
                ("since", args.since),
                ("limit", args.limit.map(|l| l.to_string())),
                ("offset", args.offset.map(|o| o.to_string())),
                ("command_chars", args.command_chars.map(|c| c.to_string())),
                (
                    "include_output",
                    args.include_output
                        .filter(|wanted| *wanted)
                        .map(|_| "true".to_string()),
                ),
            ]);
            let value = client
                .get_fleet_results(&args.fleet, &q)
                .await
                .map_err(McpError::into_rmcp)?;
            Ok(wrap_success("results", value))
        }
        TOOL_FLEET_COMMIT => commit::call(client, arguments).await,
        other => Err(RmcpError::invalid_params(
            format!("unknown fleet tool: {other}"),
            None,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_tools_are_named_and_only_the_commit_is_mutating() {
        let tools = fleet_tree_tools();
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
        assert_eq!(names, FLEET_TREE_TOOL_NAMES);
        for tool in &tools {
            let text = tool.description.as_deref().unwrap_or_default();
            assert_eq!(
                text.contains("Mutating."),
                tool.name == TOOL_FLEET_COMMIT,
                "{}",
                tool.name
            );
        }
        assert!(owns(TOOL_LIST_FLEET_RESULTS) && !owns("get_fleet"));
    }

    #[test]
    fn a_query_keeps_only_the_given_parts() {
        let q = query(vec![("since", None), ("path", Some("crates/".into()))]);
        assert_eq!(q, vec![("path", "crates/".to_string())]);
    }
    #[test]
    fn raw_result_help_describes_unknown_validity_and_precise_full_result_retrieval() {
        let tool = results_tool();
        let text = tool.description.as_deref().unwrap_or_default();
        assert!(text.contains("still_valid is null"));
        assert!(text.contains("since command start"));
        assert!(text.contains("tool success is not a test pass"));
        assert!(!text.contains("can be used as it is"));
        let schema = tool.input_schema.as_ref();
        let paths = schema["properties"]["paths"]["description"]
            .as_str()
            .unwrap_or_default();
        assert!(paths.contains("to display in changed_since"));
        let output = schema["properties"]["include_output"]["description"]
            .as_str()
            .unwrap_or_default();
        assert!(output.contains("list_session_tool_uses"));
        assert!(output.contains("use_id"));
    }
}
