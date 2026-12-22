use serde_json::json;

use super::NightSettings;
use crate::mike_state::InForce;
use crate::parts::PartSettings as _;
use crate::rerank_nightly::first_ten::{GRADING_PROMPT, turn_query_with};
use crate::settings::SettingApplies;

fn with_rows(rows: &[(&str, serde_json::Value)]) -> NightSettings {
    let in_force = InForce::default();
    for (key, value) in rows {
        in_force.set_shared_for_tests(key, value.clone());
    }
    NightSettings::in_force(&in_force)
}

#[test]
fn night_settings_declared_keep_their_keys_group_and_timing() {
    let declared = NightSettings::declared();
    let keys: Vec<&str> = declared.iter().map(|setting| setting.key).collect();

    assert_eq!(
        keys,
        [
            "rerank.tuning.enabled",
            "rerank.nightly.start_hour_utc",
            "rerank.nightly.end_hour_utc",
            "rerank.nightly.max_load_per_cpu",
            "rerank.tuning.lookback_days",
            "rerank.tuning.min_graded_searches",
            "rerank.tuning.min_gain",
            "rerank.lesson_pairs.min_score",
            "rerank.related.per_thread",
            "rerank_nightly.grading_prompt",
        ]
    );
    for setting in &declared {
        assert_eq!(setting.group, "Overnight reranking", "{}", setting.key);
        assert_eq!(
            setting.applies,
            SettingApplies::NextCycle,
            "{}",
            setting.key
        );
    }
}

#[test]
fn tuning_without_a_stored_row_is_off_and_a_stored_row_turns_it_on() {
    assert!(!with_rows(&[]).tuning_enabled);
    assert!(with_rows(&[("rerank.tuning.enabled", json!(true))]).tuning_enabled);
}

#[test]
fn grading_prompt_edited_fills_query_and_turn_and_left_blank_is_the_built_in_text() {
    let prompt =
        |stored| with_rows(&[("rerank_nightly.grading_prompt", json!(stored))]).grading_prompt;

    assert_eq!(with_rows(&[]).grading_prompt, GRADING_PROMPT);
    assert_eq!(prompt(" \n "), GRADING_PROMPT);
    assert_eq!(
        turn_query_with(
            &prompt("Turn: {turn} | Search: {query} {other}"),
            "cache {turn}",
            Some(" why miss ")
        )
        .as_deref(),
        Some("Turn: why miss | Search: cache {turn} {other}")
    );
}

#[test]
fn window_hours_out_of_range_clamp_to_a_real_hour() {
    let night = with_rows(&[
        ("rerank.nightly.start_hour_utc", json!(30)),
        ("rerank.nightly.end_hour_utc", json!(-2)),
    ]);

    assert_eq!(night.start_hour_utc, 23);
    assert_eq!(night.end_hour_utc, 0);
}

#[test]
fn window_wraps_past_midnight_and_an_empty_window_never_runs() {
    let mut night = with_rows(&[]);
    let (start, end) = (night.start_hour_utc, night.end_hour_utc);

    assert!(night.in_window(start) && night.in_window(end.saturating_sub(1)));
    assert!(!night.in_window(end));
    night.end_hour_utc = start;
    assert!((0..24).all(|hour| !night.in_window(hour)));
}
