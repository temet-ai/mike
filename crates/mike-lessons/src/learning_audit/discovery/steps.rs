use chrono::{DateTime, Utc};
use sqlx::FromRow;

use super::shell::pattern;
use std::sync::LazyLock;

use regex::Regex;

const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];
const STARTED_IN_BACKGROUND: &str = "Command running in background";
const NOT_RUN: [&str; 2] = [
    "<tool_use_error>",
    "The user doesn't want to proceed with this tool use",
];

static STALLED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^(?:Command did not complete within its|Command timed out after|Exit code 124\b)")
});
static BACKGROUND_ID: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\(ID: (\w+)\)|background with ID: (\w+)"));

#[derive(Debug, Clone, FromRow)]
pub(super) struct Step {
    pub(super) id: i64,
    pub(super) session_id: i64,
    pub(super) request_id: i64,
    pub(super) requested_at: DateTime<Utc>,
    pub(super) turn_id: Option<i64>,
    pub(super) agent_instance_id: Option<i64>,
    pub(super) tool_name: String,
    pub(super) command: String,
    pub(super) file_path: String,
    pub(super) failed: Option<bool>,
    pub(super) output: Option<String>,
    pub(super) answered_at: Option<DateTime<Utc>>,
}

impl Step {
    pub(super) fn output(&self) -> &str {
        self.output.as_deref().unwrap_or_default()
    }

    pub(super) fn reported_failure(&self) -> bool {
        self.failed == Some(true)
    }

    pub(super) fn is_edit_tool(&self) -> bool {
        EDIT_TOOLS.contains(&self.tool_name.as_str())
    }

    pub(super) fn ran(&self) -> bool {
        self.failed.is_some() && !NOT_RUN.iter().any(|text| self.output().starts_with(text))
    }

    pub(super) fn stalled(&self) -> bool {
        STALLED.is_match(self.output())
    }

    pub(super) fn left_running(&self) -> bool {
        self.output().starts_with(STARTED_IN_BACKGROUND)
            || (self.stalled() && self.background_id().is_some())
    }

    pub(super) fn background_id(&self) -> Option<&str> {
        let found = BACKGROUND_ID.captures(self.output())?;
        found
            .get(1)
            .or_else(|| found.get(2))
            .map(|name| name.as_str())
    }
}
