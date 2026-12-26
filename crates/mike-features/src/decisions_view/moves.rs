use serde::Serialize;

use crate::api::decisions_calibration::shown;
use crate::llm::decisions::moves::DecisionMove;
use crate::local_judge::LocalAnswerSettings;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MoveShown {
    #[serde(flatten)]
    pub moved: DecisionMove,
    pub in_force: bool,
    pub decided_by: String,
    pub reverses: bool,
}

fn model(answerer: &str) -> &str {
    answerer.strip_prefix("local/").unwrap_or(answerer)
}

fn changes_the_model(moved: &DecisionMove) -> bool {
    model(&moved.from_answerer) != model(&moved.to_answerer)
}

pub fn all(
    newest_first: Vec<DecisionMove>,
    settings: &LocalAnswerSettings,
    judge: &str,
) -> Vec<MoveShown> {
    let changes: Vec<DecisionMove> = newest_first.into_iter().filter(changes_the_model).collect();
    let earlier = changes.clone();
    changes
        .into_iter()
        .enumerate()
        .map(|(at, moved)| {
            let same_part = |m: &&DecisionMove| m.part == moved.part;
            let mut before = earlier.iter().skip(at + 1).filter(same_part);
            let reverses = before.any(|m| model(&m.from_answerer) == model(&moved.to_answerer));
            let newest = !earlier.iter().take(at).any(|m| m.part == moved.part);
            let now = shown(moved, settings, judge);
            MoveShown {
                in_force: newest && model(&now.moved.to_answerer) == model(&now.decided_by),
                decided_by: now.decided_by,
                moved: now.moved,
                reverses,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;

    use super::*;

    fn moved(from: &str, to: &str) -> DecisionMove {
        DecisionMove {
            point: "turn_judge".to_owned(),
            part: "corrected".to_owned(),
            from_answerer: from.to_owned(),
            to_answerer: to.to_owned(),
            labels: None,
            from_right: None,
            to_right: None,
            difference_low: None,
            difference_high: None,
            source: "a test".to_owned(),
            moved_at: DateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn only_a_move_back_to_an_earlier_answerer_is_a_reversal() {
        use crate::parts::PartSettings as _;
        let settings = LocalAnswerSettings::of_rows(&Default::default());
        let newest_first = vec![
            moved("small-1", "local/judge"),
            moved("jev", "small-1"),
            moved("local/judge", "small-1"),
        ];
        let found = all(newest_first, &settings, "local/judge");
        let marks: Vec<(bool, bool)> = found.iter().map(|m| (m.reverses, m.in_force)).collect();
        assert_eq!(marks, vec![(true, true), (false, false), (false, false)]);
    }

    #[test]
    fn a_move_between_two_names_of_one_model_is_not_shown() {
        use crate::parts::PartSettings as _;
        let settings = LocalAnswerSettings::of_rows(&Default::default());
        let newest_first = vec![
            moved("local/small-1", "small-1"),
            moved("jev", "small-1"),
            moved("small-1", "local/small-1"),
        ];
        let found = all(newest_first, &settings, "local/small-1");
        let shown: Vec<(&str, bool, bool)> = found
            .iter()
            .map(|m| (m.moved.from_answerer.as_str(), m.reverses, m.in_force))
            .collect();
        assert_eq!(shown, vec![("jev", false, true)]);
    }
}
