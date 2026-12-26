use super::*;
use crate::llm::decisions::Answer;

fn row(id: i64, text: &str, topic: Option<&str>) -> UncheckedLesson {
    UncheckedLesson {
        revision: 1,
        id,
        text: text.to_owned(),
        topic: topic.map(str::to_owned),
    }
}

fn status(chars: usize) -> Assessment {
    Assessment {
        shape: Shape::Status,
        detail: "status".to_owned(),
        chars,
    }
}

fn answered(id: i64, p: f64) -> Asked {
    Asked::answered(BTreeMap::from([(
        question_key(id),
        Answer::Noul {
            noul: p,
            confidence: None,
        },
    )]))
}

#[test]
fn candidates_are_the_lessons_worded_like_a_status_outside_verifier_topics() {
    let rows = vec![
        row(1, "Done means the tests pass.", None),
        row(2, "Done with the migration.", Some("verifier:x")),
        row(3, "Since 2026-12-01 deploy with scripts/ship.", None),
        row(4, "Always run the check.", None),
    ];
    let rule = Assessment {
        shape: Shape::Rule,
        ..status(21)
    };
    let findings = vec![(1, status(26)), (2, status(24)), (3, status(42)), (4, rule)];
    let found = candidates(&rows, &findings);
    assert_eq!(found.iter().map(|r| r.id).collect::<Vec<_>>(), vec![1, 3]);
}

#[test]
fn compose_rule_answer_above_the_floor_clears_the_lesson() {
    let rows = [row(1, "Done means the tests pass.", None)];
    let group: Vec<&UncheckedLesson> = rows.iter().collect();
    assert_eq!(compose(&answered(1, 0.9), &group), vec![(1, 0.9)]);
    assert!(compose(&answered(1, 0.4), &group).is_empty());
}

#[test]
fn compose_failed_answer_keeps_the_status_finding() {
    let rows = [row(1, "Done means the tests pass.", None)];
    let group: Vec<&UncheckedLesson> = rows.iter().collect();
    assert!(compose(&Asked::failed_with("timeout"), &group).is_empty());
}

#[test]
fn applied_score_is_the_probability_of_the_action_taken() {
    let rows = [row(1, "Done means x.", None)];
    let group: Vec<&UncheckedLesson> = rows.iter().collect();
    assert!((applied_score(&answered(1, 0.9), &group) - 0.9).abs() < 1e-9);
    assert!((applied_score(&answered(1, 0.2), &group) - 0.8).abs() < 1e-9);
}

#[test]
fn state_and_questions_cover_every_lesson_in_the_group() {
    let rows = [row(7, "Done means x.", Some("t"))];
    let group: Vec<&UncheckedLesson> = rows.iter().collect();
    assert_eq!(state(&group)["lessons"][0]["id"], 7);
    assert_eq!(state(&group)["lessons"][0]["opens_with_status_word"], true);
    assert!(questions(&group).contains_key("lesson_7"));
}

#[test]
fn only_a_text_the_model_is_sure_about_may_be_retired() {
    assert!(!may_state_a_rule(None));
    assert!(!may_state_a_rule(Some(MAX_STATUS)));
    assert!(may_state_a_rule(Some(0.31)));
}

#[test]
fn items_name_the_lesson_and_its_revision() {
    let lesson = row(7, "DONE: the deploy was fixed.", None);
    let made = items(&[&lesson]);
    assert_eq!(made[0].item_key, "lesson:7/rev:1");
    assert_eq!(made[0].features["opens_with_status_word"], 1.0);
}

#[test]
fn effects_answer_the_question_only_where_the_lesson_was_kept_or_may_be_retired() {
    let lesson = row(1, "Done with the migration.", None);
    let said = |p: f64, in_force: bool| {
        effects(&answered(1, p), &[&lesson], in_force)
            .into_iter()
            .map(|e| (e.action, e.effective))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        said(0.9, true),
        [("kept_as_rule".to_owned(), Some(json!(true)))]
    );
    assert_eq!(said(0.5, true), [("rewrite_or_keep".to_owned(), None)]);
    assert_eq!(
        said(0.1, true),
        [("rewrite_or_retire".to_owned(), Some(json!(false)))]
    );
    assert_eq!(said(0.9, false), [(NOTHING_DONE.to_owned(), None)]);
}
