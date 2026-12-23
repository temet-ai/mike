use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Shell,
    Poll,
    CodeMode,
    SubagentControl,
    Mcp,
    Hosted,
    Other,
}

impl ToolKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Poll => "poll",
            Self::CodeMode => "code_mode",
            Self::SubagentControl => "subagent_control",
            Self::Mcp => "mcp",
            Self::Hosted => "hosted",
            Self::Other => "other",
        }
    }
}

const HOSTED_TOOLS: [&str; 4] = [
    "web_search",
    "image_generation",
    "file_search",
    "code_interpreter",
];
const COLLABORATION: &str = "collaboration";

pub fn from_hook_name(name: &str) -> ToolKind {
    if name == "Bash" {
        return ToolKind::Shell;
    }
    if name.starts_with(COLLABORATION) {
        return ToolKind::SubagentControl;
    }
    if name.starts_with("mcp__") {
        return ToolKind::Mcp;
    }
    if HOSTED_TOOLS.contains(&name) {
        return ToolKind::Hosted;
    }
    ToolKind::Other
}

pub fn from_telemetry(namespace: Option<&str>, name: &str, mcp_server: Option<&str>) -> ToolKind {
    if mcp_server.is_some_and(|server| !server.is_empty()) {
        return ToolKind::Mcp;
    }
    if namespace == Some(COLLABORATION) {
        return ToolKind::SubagentControl;
    }
    match name {
        "exec_command" | "shell" | "local_shell" => ToolKind::Shell,
        "write_stdin" => ToolKind::Poll,
        "exec" => ToolKind::CodeMode,
        hosted if HOSTED_TOOLS.contains(&hosted) => ToolKind::Hosted,
        _ => ToolKind::Other,
    }
}
