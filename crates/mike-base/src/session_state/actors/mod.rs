pub mod calls;
pub mod decide;
pub mod policy;
pub mod view;

pub use calls::{
    DEFAULT_DAILY_CALL_CAP, Screen, cap, decide_cached, decide_one, note_call, over_cap, screen,
    screen_views, views_for,
};
pub use decide::{Decision, Inputs, Skip, decide};
pub use policy::{
    DAY, EVERY_KIND, OPERATORS, PEOPLE, PEOPLE_AND_SEATS, PEOPLE_SEATS_AND_CODEX, Policy, SEATS,
};
pub use view::SessionView;

pub const SESSION_ACTORS: &[&str] = &[
    "text_origin",
    "turn_judge",
    "session_judge",
    "session_end_judge",
    "supply_verdict",
    "lesson_supply",
    "correction_classifier",
    "probe_session",
    "prod_detect",
    "label_prelabel",
    "criteria_contract",
    "ended_on",
    "rule_check",
    "steerer_checklist",
    "step_class",
    "criteria_source",
    "verifier_precheck",
    "turn_guard_precheck",
    "turn_guard",
    "turn_guard_label",
    "reply_label",
    "fleet_steerer",
    "note_gate",
    "directive",
    "wake_recheck",
    "weasel_after",
    "fleet_stop_check",
    "fleet_wake_check",
    "fleet_commit_message",
    "commit_message",
    "recall_topic",
    "roster_side_call",
    "rejudge",
    "eval",
];

pub const UNCOUNTED_ACTORS: &[&str] = &["rejudge", "eval", "supply_verdict_history"];

pub const UNATTENDED_FIGURE_ACTORS: &[&str] = &[
    "session_judge",
    "session_end_judge",
    "turn_judge",
    "supply_verdict",
    "lesson_supply",
    "text_origin",
];

pub fn is_session_actor(actor: &str) -> bool {
    SESSION_ACTORS.contains(&actor)
}

pub fn counts(actor: &str) -> bool {
    is_session_actor(actor) && !UNCOUNTED_ACTORS.contains(&actor)
}

#[cfg(test)]
#[path = "names_tests.rs"]
mod names_tests;

#[cfg(test)]
#[path = "cap_db_tests.rs"]
mod cap_db_tests;
