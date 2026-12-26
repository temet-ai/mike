use super::*;
use crate::llm::decisions::Answer;
use crate::llm::decisions::asked::answered_by;

fn overlay_with(point: &str, mode: &str) -> SettingsOverlay {
    let mut o = SettingsOverlay::default();
    o.decisions_point_modes
        .insert(point.to_owned(), mode.to_owned());
    o
}

#[test]
fn point_mode_toggle_off_is_none_for_every_mode() {
    let o = overlay_with("turn_judge", "on");
    assert_eq!(point_mode(false, &o, "turn_judge"), None);
}

#[test]
fn point_mode_defaults_to_on_and_honours_shadow_and_off() {
    let d = SettingsOverlay::default();
    assert_eq!(point_mode(true, &d, "turn_judge"), Some(DecisionMode::On));
    let s = overlay_with("turn_judge", "shadow");
    assert_eq!(
        point_mode(true, &s, "turn_judge"),
        Some(DecisionMode::Shadow)
    );
    let off = overlay_with("turn_judge", "off");
    assert_eq!(point_mode(true, &off, "turn_judge"), None);
}

#[test]
fn asked_failed_on_error_missing_answer_or_refusal() {
    assert!(Asked::failed_with("timeout").failed());
    let mut a = Asked::answered(BTreeMap::from([(
        "q".to_owned(),
        Answer::Noul {
            noul: 0.9,
            confidence: None,
        },
    )]));
    assert!(!a.failed());
    assert_eq!(a.noul("q"), Some(0.9));
    a.expected = 2;
    assert!(a.failed());
    let r = Asked::answered(BTreeMap::from([("q".to_owned(), Answer::Refusal)]));
    assert!(r.failed());
}

#[test]
fn settle_failure_of_one_item_leaves_the_next_worth_asking() {
    use crate::llm::LlmError;
    let settled = |error| super::settled(1, None, Err(error));
    let unreadable = settled(LlmError::Schema(
        <serde_json::Error as serde::de::Error>::custom("no answer"),
    ));
    assert!(unreadable.failed() && !unreadable.next_would_fail());
    let capped = settled(LlmError::SessionCapReached {
        session_id: 1,
        calls: 500,
        cap: 500,
    });
    assert!(capped.failed() && !capped.next_would_fail());
    assert!(settled(LlmError::Timeout).next_would_fail());
    assert!(settled(LlmError::RateLimited { limit: 30 }).next_would_fail());
}

#[test]
fn asked_choice_reads_the_chosen_probability() {
    let a = Asked::answered(BTreeMap::from([(
        "pick".to_owned(),
        Answer::Choice {
            choice: "b".to_owned(),
            probabilities: BTreeMap::from([("a".to_owned(), 0.2), ("b".to_owned(), 0.8)]),
            confidence: None,
        },
    )]));
    assert_eq!(a.choice("pick"), Some(("b", 0.8)));
    assert_eq!(a.choice("other"), None);
}

#[test]
fn answered_by_reported_cost_carries_the_cost_on_the_asked() {
    let response = super::super::DecisionResponse {
        model: "typesafe/jev-1.14".to_owned(),
        answers: BTreeMap::new(),
        usage: crate::llm::CallUsage {
            cost_usd: Some(0.000_072),
            ..crate::llm::CallUsage::default()
        },
    };
    let asked = answered_by(Some(7), 0, response);
    assert_eq!(asked.cost_usd, Some(0.000_072));
    assert_eq!(asked.record_id, Some(7));
}
