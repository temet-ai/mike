use std::borrow::Cow;

use super::catalogue;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    Client,
    McpServer,
    Nobody,
}

#[derive(serde::Deserialize)]
struct Head<'a> {
    #[serde(borrow, default)]
    tools: Vec<ToolHead<'a>>,
}

#[derive(serde::Deserialize)]
struct ToolHead<'a> {
    #[serde(borrow, default)]
    name: Option<Cow<'a, str>>,
    #[serde(default)]
    defer_loading: bool,
}

pub fn holder(body: &[u8], client_serves: bool) -> Holder {
    let Ok(head) = serde_json::from_slice::<Head<'_>>(body) else {
        return Holder::Nobody;
    };
    let loaded: Vec<&str> = head
        .tools
        .iter()
        .filter(|tool| !tool.defer_loading)
        .filter_map(|tool| tool.name.as_deref())
        .collect();
    let lists_every = |pick: fn(&super::ProxyTool) -> &'static str| {
        catalogue()
            .iter()
            .all(|tool| loaded.iter().any(|name| is_mcp_tool(name, pick(tool))))
    };
    if client_serves && lists_every(|tool| tool.name) {
        return Holder::Client;
    }
    if lists_every(|tool| tool.mcp_tool) {
        return Holder::McpServer;
    }
    Holder::Nobody
}

fn is_mcp_tool(name: &str, tool: &str) -> bool {
    name.strip_prefix("mcp__")
        .and_then(|rest| rest.strip_suffix(tool))
        .and_then(|server| server.strip_suffix("__"))
        .is_some_and(|server| !server.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MCP_LOADED: &[u8] =
        br#"{"messages":[],"tools":[{"name":"Read"},{"name":"mcp__mike__get_workspace_roster"}]}"#;
    const MCP_DEFERRED: &[u8] = br#"{"messages":[{"role":"user","content":"deferred tools: mcp__mike__get_workspace_roster"}],"tools":[{"name":"ToolSearch"},{"name":"mcp__mike__get_workspace_roster","defer_loading":true}]}"#;
    const TETHER: &[u8] = br#"{"messages":[],"tools":[{"name":"Read"},{"name":"mcp__tether__mike_session_roster"}]}"#;
    const WITHOUT: &[u8] =
        br#"{"messages":[{"role":"user","content":"hi"}],"tools":[{"name":"Read"}]}"#;

    #[test]
    fn holder_loaded_mcp_tool_is_the_mcp_server() {
        assert_eq!(holder(MCP_LOADED, true), Holder::McpServer);
    }

    #[test]
    fn holder_deferred_or_listed_mcp_tool_is_nobody() {
        assert_eq!(holder(MCP_DEFERRED, true), Holder::Nobody);
    }

    #[test]
    fn holder_without_any_copy_is_nobody() {
        assert_eq!(holder(WITHOUT, true), Holder::Nobody);
    }

    #[test]
    fn holder_client_copy_with_toggle_on_is_the_client() {
        assert_eq!(holder(TETHER, true), Holder::Client);
    }

    #[test]
    fn holder_client_copy_with_toggle_off_is_nobody() {
        assert_eq!(holder(TETHER, false), Holder::Nobody);
    }

    #[test]
    fn holder_deferred_client_copy_is_nobody() {
        let body = br#"{"tools":[{"name":"mcp__tether__mike_session_roster","defer_loading":true}]}"#;
        assert_eq!(holder(body, true), Holder::Nobody);
    }

    #[test]
    fn holder_continuation_without_tools_is_nobody() {
        let body = br#"{"messages":[{"role":"user","content":"mcp__tether__mike_session_roster"}],"thread":{"type":"continue"}}"#;
        assert_eq!(holder(body, true), Holder::Nobody);
    }

    #[test]
    fn holder_any_server_name_counts() {
        let body = br#"{"tools":[{"name":"mcp__mike-local__get_workspace_roster"}]}"#;
        assert_eq!(holder(body, true), Holder::McpServer);
    }

    #[test]
    fn holder_bare_or_serverless_name_is_nobody() {
        let body = br#"{"tools":[{"name":"get_workspace_roster"},{"name":"mcp____get_workspace_roster"},{"name":"mike_session_roster"}]}"#;
        assert_eq!(holder(body, true), Holder::Nobody);
    }

    #[test]
    fn holder_unparseable_body_is_nobody() {
        assert_eq!(holder(b"not json", true), Holder::Nobody);
    }
}
