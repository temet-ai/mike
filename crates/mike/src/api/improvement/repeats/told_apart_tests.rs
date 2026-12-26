use chrono::DateTime;
use uuid::Uuid;

use super::*;

fn said(project: &str, text: &str) -> PushbackPrompt {
    PushbackPrompt {
        turn_id: 1,
        session_id: Uuid::nil(),
        at: DateTime::UNIX_EPOCH,
        project_path: project.to_owned(),
        text: text.to_owned(),
        embedding: vec![1.0, 0.0],
        kind: None,
        said_before: None,
        answers_turn: None,
        asked: text.to_owned(),
    }
}

#[test]
fn two_asks_about_different_issues_are_told_apart_and_one_without_a_number_is_not() {
    let review = said("/p/a", "review #249 please");
    assert!(are_other_asks(&review, &said("/p/a", "review #250 please")));
    assert!(!are_other_asks(&review, &said("/p/a", "review #249 now")));
    assert!(!are_other_asks(
        &review,
        &said("/p/a", "review the change please")
    ));
}

#[test]
fn the_same_pointing_words_in_two_projects_are_two_asks() {
    let here = said("/p/a", "fix it again");
    assert!(are_other_asks(&here, &said("/p/b", "fix it again")));
    assert!(!are_other_asks(&here, &said("/p/a", "fix it again")));
    let whole = "keep the build from slowing down this machine";
    assert!(!are_other_asks(&said("/p/a", whole), &said("/p/b", whole)));
}

#[test]
fn an_ask_that_is_one_ask_everywhere_is_never_told_apart() {
    let status = |project| PushbackPrompt {
        kind: Some(AskKind::Status),
        ..said(project, "is that done")
    };
    assert!(!are_other_asks(&status("/p/a"), &status("/p/b")));
}

#[test]
fn tell_apart_marks_both_directions_and_nothing_else() {
    let kept = [
        said("/p/a", "review #249 please"),
        said("/p/a", "review #250 please"),
        said("/p/a", "write it plainly"),
    ];
    let mut sim = vec![vec![0.9; 3]; 3];
    let apart = tell_apart(&kept, &mut sim);
    assert_eq!(
        apart,
        vec![Pair {
            i: 0,
            j: 1,
            cosine: 0.9
        }]
    );
    assert_eq!(sim[0], [0.9, APART, 0.9]);
    assert_eq!(sim[1], [APART, 0.9, 0.9]);
}
