use std::collections::HashSet;

use super::*;
use crate::lesson_cache::snapshot::LessonRoute;

fn lesson(id: i64) -> InjectableLesson {
    InjectableLesson {
        id,
        kind: "correction".to_owned(),
        text: format!("rule {id}"),
        topic: Some("caching".to_owned()),
        agent_id: None,
        revision: 1,
        route: LessonRoute::Injection,
        source_session: None,
        audience: None,
        situational: false,
    }
}

fn judged(
    lesson: &InjectableLesson,
    call: SituationCall,
    by_the_fit: Option<SelectionCall>,
) -> Judged<'_> {
    let selection = by_the_fit.map(|call| SelectionEstimate {
        useful: None,
        applicable: 0.4,
        call,
        fit: 7,
    });
    Judged {
        placed: Placed {
            lesson,
            relevance: 0.5,
            choice: Choice {
                selection,
                ..Choice::TEXT
            },
        },
        call,
    }
}

fn ids(rows: &[Placed<'_>]) -> Vec<i64> {
    rows.iter().map(|placed| placed.lesson.id).collect()
}

fn placed_with(fit: Option<SelectionCall>, topics: Option<&HashSet<i64>>) -> [Vec<i64>; 3] {
    let lessons: Vec<InjectableLesson> = (1..=5).map(lesson).collect();
    let calls = [
        SituationCall::Text,
        SituationCall::Hold(-0.4),
        SituationCall::Rank(0.1),
        SituationCall::Rank(0.3),
        SituationCall::Text,
    ];
    let rows = lessons
        .iter()
        .zip(calls)
        .map(|(lesson, call)| judged(lesson, call, fit))
        .collect();
    let found = sorted(rows, topics);
    [
        ids(&found.likely),
        ids(&found.situation_held),
        ids(&found.unlikely),
    ]
}

#[test]
fn a_fit_that_abstains_leaves_the_order_and_the_situation_holds_as_they_were() {
    let without_a_fit = placed_with(None, None);
    assert_eq!(without_a_fit, [vec![4, 3, 1, 5], vec![2], vec![]]);
    assert_eq!(placed_with(Some(SelectionCall::Ask), None), without_a_fit);
}

#[test]
fn a_fit_that_keeps_or_holds_goes_before_the_situation_rule() {
    let kept = placed_with(Some(SelectionCall::Keep), None);
    assert_eq!(kept, [vec![4, 3, 1, 2, 5], vec![], vec![]]);
    let held = placed_with(Some(SelectionCall::Hold), None);
    assert_eq!(held, [vec![], vec![], vec![1, 2, 3, 4, 5]]);
}

#[test]
fn a_topic_line_keeps_the_rule_of_today_whatever_the_fit_says() {
    let topics: HashSet<i64> = (1..=5).collect();
    let without_a_fit = placed_with(None, Some(&topics));
    for call in [SelectionCall::Keep, SelectionCall::Hold] {
        assert_eq!(placed_with(Some(call), Some(&topics)), without_a_fit);
    }
}
