use serde_json::json;

use super::Ours;
use super::routes::Lane;
use crate::settings::SettingsOverlay;

const TOKENS_IN_THE_LONGEST: u64 = 9_000;
const TOKENS_A_SECOND_WHILE_TRAINING: u64 = 500;

#[test]
fn a_long_message_that_is_read_whole_goes_with_the_background_work() {
    let turn = |point: &'static str, chars: usize| {
        let ours = Ours::at(point, &SettingsOverlay::default());
        ours.turn_of(&json!({ "message": "a".repeat(chars) })).0
    };
    assert_eq!(turn("correction_classifier", 15_000), Lane::Soon);
    assert_eq!(turn("correction_classifier", 17_000), Lane::Background);
    assert_eq!(turn("leaf_judge", 17_000), Lane::Soon, "its text is cut");
    assert_eq!(turn("thread_pick", 17_000), Lane::Waited);
}

#[test]
fn the_background_lane_leaves_time_for_the_longest_text_while_the_model_is_trained() {
    let takes = TOKENS_IN_THE_LONGEST / TOKENS_A_SECOND_WHILE_TRAINING;
    assert!(Lane::Background.within().as_secs() >= 3 * takes);
    let half = takes * 16_000 / 28_000;
    assert!(Lane::Soon.within().as_secs() > half);
}
