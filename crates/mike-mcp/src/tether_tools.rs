use std::time::Duration;

use rmcp::model::Tool;

use crate::client::InspectClient;
use crate::tools::Profile;

const WAIT: Duration = Duration::from_secs(3);
const MOD_DIRS_VAR: &str = "CLAUDE_CODE_PLUGIN_DIRS";

const TETHER_GIVES: &[(&str, &[&str])] = &[
    (
        "thread_tools",
        &[
            "record_lesson",
            "work_thread_list",
            "work_thread_get",
            "work_thread_checkpoint",
            "work_thread_add_entry",
        ],
    ),
    (
        "mail_tools",
        &["send_session_message", "ack_session_message"],
    ),
];

pub(crate) fn installed_in(mod_dirs: Option<&str>) -> bool {
    mod_dirs
        .into_iter()
        .flat_map(|dirs| dirs.split(':'))
        .any(|dir| dir.trim_end_matches('/').rsplit('/').next() == Some("tether"))
}

pub(crate) fn installed() -> bool {
    installed_in(std::env::var(MOD_DIRS_VAR).ok().as_deref())
}

pub(crate) async fn groups(
    client: &InspectClient,
    profile: Profile,
    session: Option<&str>,
    installed: bool,
) -> Vec<String> {
    let Some(session) = session.filter(|_| installed && profile == Profile::Core) else {
        return Vec::new();
    };
    let asked = client.client_tool_groups(session, WAIT);
    match tokio::time::timeout(WAIT + Duration::from_secs(1), asked).await {
        Ok(Ok(groups)) => groups,
        outcome => {
            tracing::info!(
                ?outcome,
                "mike-mcp could not learn which tools tether gives this session; it lists all its own"
            );
            Vec::new()
        }
    }
}

pub(crate) fn without_doubles(tools: Vec<Tool>, groups: &[String]) -> Vec<Tool> {
    tools
        .into_iter()
        .filter(|tool| {
            !TETHER_GIVES.iter().any(|(group, names)| {
                groups.iter().any(|given| given == group) && names.contains(&tool.name.as_ref())
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "tether_tools_tests.rs"]
mod tests;
