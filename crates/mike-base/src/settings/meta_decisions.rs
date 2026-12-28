use super::{SettingApplies, SettingKind, SettingMeta, SettingScope};

pub const MODES: &[&str] = &["off", "shadow", "on"];
pub const CLAUDE_PLAN_SHARE_KEY: &str = "decisions.claude_plan_share_pct";
pub const DEFAULT_CLAUDE_PLAN_SHARE_PCT: i64 = 80;
pub const LOCAL_CORRECTIONS_KEY: &str = "local_answers.corrections";
pub const BUILT_IN_CORRECTIONS: &str = "built-in";
pub const LOCAL_URL_KEY: &str = "local_answers.url";
pub const DEFAULT_LOCAL_URL: &str = "http://127.0.0.1:11437";
pub const LOCAL_MODEL_KEY: &str = "local_answers.model";
pub const DEFAULT_LOCAL_MODEL: &str = "qwen3-4b-decisions-2";

pub struct PointSetting {
    pub point: &'static str,
    pub mode_key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

macro_rules! points {
    ($(($point:literal, $label:literal, $desc:literal)),* $(,)?) => {
        pub const POINTS: &[PointSetting] = &[$(PointSetting {
            point: $point,
            mode_key: concat!("decisions.", $point, ".mode"),
            label: $label,
            description: $desc,
        }),*];
    };
}

points![
    (
        "turn_judge",
        "Turn judge",
        "The decision model answers the turn judge's atomic questions (correct, accept, redirect, abandon, backed by a check) and code composes the label."
    ),
    (
        "correction_classifier",
        "Correction classifier",
        "The decision model decides whether the operator's message corrects the previous turn."
    ),
    (
        "session_judge",
        "Session judge",
        "The decision model picks the session outcome and scores its quality."
    ),
    (
        "lesson_supply",
        "Lesson supply floor",
        "The decision model decides whether a lesson would change what the session does next before it is supplied."
    ),
    (
        "thread_pick",
        "Thread pick",
        "The decision model picks which work thread a prompt continues, or none."
    ),
    (
        "recall_topic",
        "Recall topic",
        "The decision model maps a typed recall topic to a catalog topic, or none."
    ),
    (
        "lesson_shape",
        "Lesson shape",
        "The decision model decides whether a lesson states a rule a later session can act on."
    ),
    (
        "topic_assign",
        "Topic assigner",
        "The decision model picks an existing topic for a new lesson, or new."
    ),
    (
        "lesson_relation",
        "Lesson relations",
        "The decision model classifies how two lessons relate."
    ),
    (
        "lesson_relate",
        "Write-time relate",
        "The decision model decides how a proposed lesson relates to its nearest existing lessons."
    ),
    (
        "lesson_audience",
        "Lesson audience",
        "The decision model decides whether a lesson is for the session a person works in or for any session."
    ),
    (
        "topic_merge",
        "Topic merge",
        "The decision model decides whether two topics cover the same area of work."
    ),
    (
        "semantic_tag",
        "Semantic tagger",
        "The decision model picks the correction pattern a turn matches, or none."
    ),
    (
        "supply_verdict",
        "Supply verdict",
        "The decision model decides whether a supplied memory item was used, corrected anyway or ignored."
    ),
    (
        "search_grade",
        "Search grade",
        "The decision model decides whether a search result answers its query."
    ),
    (
        "repeats_group",
        "Repeats grouping",
        "The decision model decides whether two requests restate the same ask."
    ),
    (
        "skill_trigger",
        "Skill trigger eval",
        "The decision model picks which skill, if any, a message should load."
    ),
    (
        "proposal_order",
        "Proposal queue order",
        "The decision model orders the proposal queue by its accept, reject or duplicate guess; it never accepts."
    ),
    (
        "label_prelabel",
        "Label pre-labelling",
        "The decision model pre-labels turns so only uncertain ones go to review."
    ),
    (
        "probe_session",
        "Probe session",
        "The decision model decides whether a session is a probe."
    ),
    (
        "directive",
        "Directive authorise or forbid",
        "The decision model decides whether a sentence authorises, forbids or neither for an action class."
    ),
    (
        "prod_detect",
        "Prod detection",
        "The decision model decides whether an operator message only nudges the session to continue."
    ),
    (
        "diagnostic_phrase",
        "Diagnostic phrases",
        "The decision model decides whether a matched phrase excuses skipped work."
    ),
    (
        "weasel_after",
        "Weasel words after the stream",
        "The decision model decides whether a matched weasel word is used as one."
    ),
    (
        "gate_blame",
        "Gate blame",
        "The decision model picks the commit or seat a failing gate belongs to."
    ),
    (
        "code_finding_keep",
        "Code finding reasons",
        "The decision model decides whether a session's reason for keeping flagged code is good enough."
    ),
    (
        "change_author",
        "Change author",
        "The decision model picks the session that made an unattributed change."
    ),
    (
        "blocked_dialog",
        "Blocked dialog",
        "The decision model names the dialog a launched session is blocked on."
    ),
    (
        "needs_operator",
        "Needs operator",
        "The decision model decides whether a raised question needs the operator."
    ),
    (
        "problem_solver",
        "Problem solver pick",
        "The decision model picks the fleet problem solver's action."
    ),
    (
        "leaf_judge",
        "Fleet leaf judge",
        "The decision model answers one question per criterion for a fleet leaf. It can pass a report; one it would fail goes to the larger model."
    ),
    (
        "mail_reply_link",
        "Mail reply linkage",
        "The decision model picks which inbox message a reply answers."
    ),
    (
        "project_merge",
        "Project merge suggestion",
        "The decision model suggests projects that are the same; it never merges."
    ),
    (
        "thread_status",
        "Thread status suggestion",
        "The decision model suggests when a work thread looks finished or parked."
    ),
    (
        "docs_agent",
        "Docs agent",
        "The decision model decides which doc categories a change touches."
    ),
    (
        "log_group",
        "Log grouping",
        "The decision model decides whether two log lines are the same problem."
    ),
];

#[path = "meta_decisions_fleet.rs"]
mod fleet;
pub use fleet::{FLEET_POINTS, FleetPoint};

pub fn area(point: &str) -> &'static str {
    match point {
        "prod_detect" | "diagnostic_phrase" | "weasel_after" => "steering",
        "turn_judge"
        | "correction_classifier"
        | "session_judge"
        | "supply_verdict"
        | "label_prelabel" => "judges",
        "lesson_supply" | "thread_pick" | "recall_topic" | "lesson_shape" | "topic_assign"
        | "lesson_relation" | "lesson_relate" | "lesson_audience" | "topic_merge"
        | "semantic_tag" | "search_grade" | "repeats_group" | "skill_trigger"
        | "proposal_order" => "memory and lessons",
        "probe_session" | "directive" => "capture",
        p if p.starts_with("fleet_") => "fleet",
        _ => "launch, mail and tools",
    }
}

pub fn is_registered(point: &str) -> bool {
    POINTS.iter().any(|p| p.point == point) || FLEET_POINTS.iter().any(|p| p.point == point)
}

pub fn point_setting(key: &str) -> Option<&'static PointSetting> {
    POINTS.iter().find(|p| p.mode_key == key)
}

fn base(key: &'static str, label: &'static str, description: &'static str) -> SettingMeta {
    SettingMeta {
        key,
        group: "Decisions",
        kind: SettingKind::String,
        scope: SettingScope::Global,
        applies: SettingApplies::NextCycle,
        default: serde_json::Value::Null,
        label,
        description,
        min_i64: None,
        max_i64: None,
        min_f64: None,
        max_f64: None,
        max_len: None,
        enum_variants: None,
    }
}

fn point_entries() -> impl Iterator<Item = SettingMeta> {
    POINTS.iter().map(|p| SettingMeta {
        kind: SettingKind::Enum,
        default: serde_json::Value::String("on".to_owned()),
        enum_variants: Some(MODES),
        ..base(p.mode_key, p.label, p.description)
    })
}

pub fn entries() -> Vec<SettingMeta> {
    let mut out = fixed_entries();
    out.extend(point_entries());
    out
}

fn fixed_entries() -> Vec<SettingMeta> {
    vec![
        SettingMeta {
            default: serde_json::Value::String(BUILT_IN_CORRECTIONS.to_owned()),
            max_len: Some(40_000),
            ..base(
                LOCAL_CORRECTIONS_KEY,
                "Corrections of the local model",
                "How the local model's probabilities are read, per point and question, as JSON. They belong to one model: set them together with local_answers.model. built-in: the ones that came with mike.",
            )
        },
        SettingMeta {
            kind: SettingKind::Int,
            default: serde_json::Value::from(DEFAULT_CLAUDE_PLAN_SHARE_PCT),
            min_i64: Some(1),
            max_i64: Some(100),
            ..base(
                CLAUDE_PLAN_SHARE_KEY,
                "Claude plan left to sessions (percent used)",
                "mike's background work on Claude (turn and supply verdicts, second answers, lesson proposals and relations) stops when this share of the plan's five-hour or weekly limit is used, and goes on when it is lower again. What a session, a fleet or the steerer waits for goes on.",
            )
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_row_applies_to_its_point() {
        let overlay = crate::settings::apply_db_rows_to_overlay(vec![(
            "decisions.prod_detect.mode".to_owned(),
            serde_json::json!("shadow"),
        )]);
        let mode = overlay.decisions_point_modes.get("prod_detect");
        assert_eq!(mode.map(String::as_str), Some("shadow"));
    }

    #[test]
    fn rows_of_the_settings_that_went_with_jev_are_read_over() {
        let kept = crate::settings::apply_db_rows_to_overlay(vec![
            ("decisions.jev_points".to_owned(), serde_json::json!("none")),
            ("decisions.timeout_ms".to_owned(), serde_json::json!(900)),
        ]);
        let default = crate::settings::SettingsOverlay::default();
        assert_eq!(kept.decisions_point_modes, default.decisions_point_modes);
        assert_eq!(kept.decisions_local_url, default.decisions_local_url);
    }

    #[test]
    fn decisions_mode_row_outside_the_enum_keeps_the_default() {
        let overlay = crate::settings::apply_db_rows_to_overlay(vec![(
            "decisions.prod_detect.mode".to_owned(),
            serde_json::json!("sometimes"),
        )]);
        assert_eq!(overlay.decisions_point_modes.get("prod_detect"), None);
    }

    #[test]
    fn every_decisions_entry_is_registered() {
        for entry in entries() {
            assert!(
                crate::settings::meta::SETTINGS_META
                    .iter()
                    .any(|m| m.key == entry.key),
                "{} is not in SETTINGS_META",
                entry.key
            );
        }
    }
}
