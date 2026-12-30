use super::Ours;
use super::routes::Lane;
use crate::settings::SettingsOverlay;

const TOKENS_IN_THE_LONGEST: u64 = 9_000;
const TOKENS_A_SECOND_WHILE_TRAINING: u64 = 500;

#[test]
fn each_point_keeps_the_time_of_its_lane() {
    let within = |point: &'static str| Ours::at(point, &SettingsOverlay::default()).within();
    assert_eq!(within("correction_classifier"), Lane::Soon.within());
    assert_eq!(within("turn_judge"), Lane::Background.within());
    assert_eq!(within("session_judge"), Lane::Background.within());
}

#[test]
fn each_lane_leaves_time_for_its_longest_text_while_the_model_is_trained() {
    let takes = TOKENS_IN_THE_LONGEST / TOKENS_A_SECOND_WHILE_TRAINING;
    assert!(Lane::Background.within().as_secs() >= 3 * takes);
    let of_a_correction = takes * 8_000 / 28_000;
    assert!(Lane::Soon.within().as_secs() >= 3 * of_a_correction);
}
