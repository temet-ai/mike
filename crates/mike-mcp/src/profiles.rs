use std::collections::HashSet;

use rmcp::model::Tool;

use crate::tools::{CORE_TOOL_NAMES, all_tools, mail};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Profile {
    #[default]
    Core,
    Full,
}

impl Profile {
    pub const NAMES: &'static str = "core|full";

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "core" | "lean" | "default" => Some(Self::Core),
            "full" | "all" => Some(Self::Full),
            _ => None,
        }
    }
}

pub const FULL_ONLY_TOOLS: &[&str] = &[
    "confirm_message_receipt",
    "register_workspace_session",
    "verify_message_read",
    "workspace_heartbeat",
];

pub const ONLY_IN_FULL: &[&str] = &[
    "list_conditions",
    "cancel_condition",
    "define_project",
    "register_project_location",
    "session_tool_use_stats",
    "delete_session_note",
    "work_thread_add_entry",
    "diagnostic_memory",
    "create_prompt_composition",
    "update_prompt_composition",
    "delete_prompt_composition",
    "list_prompt_anomalies",
    "list_config_changes",
    "get_config_snapshot",
    "list_eval_bundles",
    "get_session_dossier",
    "get_turn_facts",
    "list_eval_labels",
    "get_turn_verdicts",
    "list_turn_verdicts",
    "list_steerer_evaluations",
    "get_eval_rates",
    "list_eval_alarms",
    "list_eval_runs",
    "get_eval_run",
    "list_eval_run_items",
    "list_eval_gates",
    "get_eval_gate",
    "get_semantic_status",
    "get_semantic_neighbours",
    "get_semantic_item",
    "list_pattern_assignments",
    "list_pattern_candidates",
    "get_embedding_drift",
    "get_session_verdicts",
    "list_eval_session_end_items",
    "get_steer_questions",
    "list_steer_question_events",
    "get_cross_session_calibration",
    "list_directive_proposals",
    "list_supplied_items",
    "wright_checks",
];

pub fn core_names() -> Vec<&'static str> {
    CORE_TOOL_NAMES
        .iter()
        .chain(mail::MAIL_TOOL_NAMES.iter())
        .copied()
        .filter(|n| !FULL_ONLY_TOOLS.contains(n))
        .collect()
}

pub fn tools_for(profile: Profile) -> Vec<Tool> {
    match profile {
        Profile::Full => all_tools(),
        Profile::Core => {
            let served: HashSet<&str> = core_names().into_iter().collect();
            all_tools()
                .into_iter()
                .filter(|t| served.contains(t.name.as_ref()))
                .collect()
        }
    }
}

#[cfg(test)]
#[path = "profiles_tests.rs"]
mod tests;
