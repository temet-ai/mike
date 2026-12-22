use super::{DryRun, NoRule};
use crate::lesson_proposer::finish_checks::groups::{Groups, ReadFind};
use crate::lesson_proposer::relate::WriteTimeVerdict;

fn find(turn_id: i64, session_id: i64) -> ReadFind {
    ReadFind {
        turn_id,
        session_id,
        project_id: 4,
        rule: "Update the guide with the page.".to_owned(),
        kind: "correction".to_owned(),
        reason: "The guide still described the old button.".to_owned(),
        missing: "One thing was missing:\nthe guide.".to_owned(),
        embedding: vec![1.0, 0.0],
    }
}

fn run() -> DryRun {
    let mut written = Groups::default();
    written.wait(find(11, 1));
    written.write(find(12, 2), &WriteTimeVerdict::store(), &[], vec![1.0, 0.0]);
    let alone = ReadFind {
        rule: "Name the file in the summary.".to_owned(),
        embedding: vec![0.0, 1.0],
        ..find(13, 3)
    };
    written.wait(alone);
    DryRun {
        finds: 4,
        written,
        no_rule: vec![NoRule {
            turn_id: 14,
            reason: "It waited for a review.".to_owned(),
        }],
        ..DryRun::default()
    }
}

#[test]
fn render_prints_the_groups_the_waiting_finds_and_the_totals() {
    let text = run().render(false);
    for expected in [
        "Group 1 (project 4): NEW LESSON\n  Update the guide with the page.\n",
        "  - turn 11 in session 1: ",
        "  - turn 12 in session 2: ",
        "Left out by one session only, so no lesson:\n  - turn 13 in session 3: Name the file",
        "Without a rule (1):\n  - turn 14: It waited for a review.\n",
        "Finds: 4. New lessons: 1. Lessons given evidence: 0. Already covered: 0. Waiting for a repeat: 1. Without a rule: 1. Not read: 0.\n",
    ] {
        assert!(text.contains(expected), "{expected:?} is not in:\n{text}");
    }
    assert!(!text.contains("One thing was missing"), "{text}");
}

#[test]
fn render_with_texts_prints_the_whole_find() {
    let text = run().render(true);
    assert!(
        text.contains("    | One thing was missing:\n    | the guide.\n"),
        "{text}"
    );
}
