use super::*;
use crate::project_review::assessment::{Assessment, Change, Counts};
use crate::project_review::test_support::generated;

fn disputed(id: i64) -> Lesson {
    Lesson {
        disputed: 1,
        ..generated(id, Counts::from([12, 8, 1, 4, 0]))
    }
}

fn of_two() -> Withdrawal {
    Withdrawal {
        lesson: disputed(1),
        same_rule: Some(Lesson {
            text: disputed(1).text,
            ..generated(2, Counts::default())
        }),
        evidence: vec![7],
    }
}

#[test]
fn a_withdrawal_leaves_out_the_second_lesson_when_that_one_changed_meanwhile() {
    let shown = of_two();
    let now: Vec<Lesson> = shown.lessons().cloned().collect();
    assert_eq!(shown.still_allowed(&now), Ok(vec![1, 2]));
    let mut edited = now.clone();
    edited[1].revision = 2;
    assert_eq!(shown.still_allowed(&edited), Ok(vec![1]));
    let mut related = now;
    related[1].text.push_str(" Only for this task.");
    assert_eq!(shown.still_allowed(&related), Ok(vec![1]));
    let decided: Vec<_> = shown
        .entries(&[1])
        .into_iter()
        .map(|e| (e.id, e.decision, e.prompt_only))
        .collect();
    assert_eq!(
        decided,
        [(1, Decision::Watch, false), (2, Decision::Watch, false)]
    );
}

#[test]
fn a_withdrawal_is_refused_when_its_lesson_was_edited_or_lost_its_dispute() {
    let shown = of_two();
    let mut edited = disputed(1);
    edited.revision = 2;
    let judged_again = generated(1, Counts::default());
    for now in [vec![], vec![edited], vec![judged_again]] {
        assert!(shown.still_allowed(&now).is_err());
    }
}

#[test]
fn a_saved_withdrawal_is_distinct_from_narrowing_delivery() -> anyhow::Result<()> {
    let saved = Assessment::default().next(Change {
        lessons: of_two().entries(&[1, 2]),
        ..Change::default()
    });
    assert!(
        saved
            .render()
            .contains("watched in v1: 12/8/1/4/0 (withdrawn from delivery)")
    );
    let json = serde_json::to_string(&saved)?;
    assert!(json.contains("\"d\":\"watch\"") && !json.contains("prompt_only"));
    Ok(())
}
