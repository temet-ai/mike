use super::*;
use crate::project_review::assessment::{Change, Finding};
use crate::project_review::test_support::verdicts_in;

#[test]
fn the_fixed_text_keeps_its_share_so_that_evidence_always_has_room() {
    let fixed = chars(SYSTEM)
        + [LAST, MERGED, QUESTIONS, FILES, VERDICTS]
            .map(chars)
            .iter()
            .sum::<usize>()
        + COUNTS_ROOM
        + 4 * chars(NONE)
        + PROJECT_CHARS
        + 80;
    assert!(fixed <= FIXED_CHARS, "{fixed}");
}

#[test]
fn a_waiting_checkpoint_or_question_of_a_merge_is_asked_about_without_an_open_lesson() {
    let empty = Input::default();
    assert!(matches!(empty.review(), Review::NothingToAsk { .. }));
    let merged = Input {
        carried: vec![Carried {
            checkpoint_id: 1,
            project: "b".to_owned(),
            version: 1,
            findings: vec![Finding::new("theirs", "")],
        }],
        ..Input::default()
    };
    let Review::Ask(request) = merged.review() else {
        panic!("a merged project's findings wait to be read");
    };
    assert!(request.user.contains("- M1 theirs"));
    assert!(verdicts_in(&request.user).is_empty());
    let question = |last_shown_by| OpenQuestion {
        id: 1,
        lesson_id: 1,
        question: "q".to_owned(),
        waits_for: String::new(),
        evidence: Vec::new(),
        source_project: Some("b".to_owned()),
        last_shown_by,
    };
    for (shown, asks) in [(None, true), (Some(9), false)] {
        let input = Input {
            questions: vec![question(shown)],
            ..Input::default()
        };
        assert_eq!(matches!(input.review(), Review::Ask(_)), asks);
    }
}

#[test]
fn a_request_of_the_greatest_parts_stays_within_its_limit() {
    let wide = |n: usize| Finding::new(&format!("{n}{}", "p".repeat(300)), &"d".repeat(300));
    let input = Input {
        project: "x".repeat(400),
        last: Assessment::default().next(Change {
            findings: (0..10).map(wide).collect(),
            ..Change::default()
        }),
        questions: (0..30)
            .map(|id| OpenQuestion {
                id,
                lesson_id: id,
                question: "q".repeat(220),
                waits_for: "w".repeat(100),
                evidence: vec![10_000_000; 10],
                source_project: Some(format!("{id}{}", "n".repeat(90))),
                last_shown_by: None,
            })
            .collect(),
        carried: (0..3)
            .map(|id| Carried {
                checkpoint_id: id,
                project: "m".repeat(300),
                version: 1,
                findings: (0..10).map(wide).collect(),
            })
            .collect(),
        max_chars: 500,
        ..Input::default()
    };
    let Review::Ask(request) = input.review() else {
        panic!("there is something to ask");
    };
    assert!(request.chars() <= MAX_CHARS, "{}", request.chars());
    assert_eq!(request.merged.waiting, 1);
}
