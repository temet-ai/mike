use super::overtaken::{GivenLesson, LaterResult, Sign, judge, results_after_lessons};
use super::test_steps::{at, bash, edit, lesson, session, turn};

fn given() -> GivenLesson {
    GivenLesson {
        lesson_id: 5,
        session_id: Some(1),
        saved_at: at(1),
        project: Some("/work/app".to_owned()),
        replacement_id: None,
        supplies: 3,
        sessions: 3,
        used: 0,
        disputed: 0,
        corrected_anyway: 0,
        ignored: 1,
        not_applicable: 2,
        unjudged: 0,
        supplies_after_replacement: 0,
        last_supplied_at: at(50),
    }
}

fn passed(minute: i64) -> LaterResult {
    LaterResult {
        session_uuid: "session".to_owned(),
        check: "cargo_test",
        request_ids: vec![1, 4],
        passed_at: at(minute),
    }
}

fn signs(given: GivenLesson, result: Option<LaterResult>) -> Vec<Sign> {
    judge(given, result).map_or_else(Vec::new, |advice| advice.signs)
}

#[test]
fn judge_lists_nothing_for_a_lesson_that_was_only_not_applicable() {
    assert!(signs(given(), None).is_empty());
}

#[test]
fn judge_counts_a_later_pass_only_when_the_lesson_went_out_after_it() {
    assert_eq!(
        signs(given(), Some(passed(40))),
        [Sign::CheckPassedAfterSaving]
    );
    assert!(signs(given(), Some(passed(60))).is_empty());
}

#[test]
fn judge_keeps_use_and_dispute_side_by_side() {
    let disputed = GivenLesson {
        used: 9,
        disputed: 1,
        ..given()
    };
    let advice = judge(disputed, None);
    assert_eq!(
        advice.map(|advice| (advice.signs, advice.used, advice.disputed)),
        Some((vec![Sign::FollowedAndDisputed], 9, 1))
    );
}

#[test]
fn results_after_lessons_link_a_warning_to_the_pass_that_followed_it() {
    let failed = "Summary [ 1.0s] 9 tests run: 7 passed, 2 failed, 0 skipped";
    let done = "Summary [ 1.0s] 9 tests run: 9 passed, 0 skipped";
    let mut evidence = session(
        vec![
            bash(1, "cargo nextest run -p app", failed),
            edit(3),
            bash(4, "cargo nextest run -p app", done),
        ],
        vec![turn(1, 1..=9)],
    );
    evidence.lessons = vec![
        lesson(5, 2, "Do not trust nextest on this machine."),
        lesson(6, 2, "Use short titles."),
        lesson(7, 5, "Do not trust nextest on this machine."),
    ];
    let found = results_after_lessons(&evidence);
    assert_eq!(found.keys().copied().collect::<Vec<_>>(), [5]);
    assert_eq!(found[&5].request_ids, [1, 3, 4]);
}
