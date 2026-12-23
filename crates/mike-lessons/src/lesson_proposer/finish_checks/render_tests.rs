use crate::lesson_proposer::finish_checks::compare::{Candidate, Compared, Decision};
use crate::lesson_proposer::finish_checks::dry_run::{DryRun, FindSource, NoRule};
use crate::lesson_proposer::finish_checks::groups::{Groups, ReadFind};

fn compared(candidate: Candidate, distance: f32, same: bool) -> Compared {
    Compared {
        candidate,
        distance,
        same,
        reason: "why".to_owned(),
        text: "the other text".to_owned(),
    }
}

fn find(number: i64, session_id: i64, compared: Vec<Compared>) -> ReadFind {
    ReadFind {
        number,
        session_id,
        project_id: 4,
        rule: "Write a new thing into its list.".to_owned(),
        kind: "correction".to_owned(),
        reason: "The list did not name it.".to_owned(),
        missing: "One thing was missing:\nthe list.".to_owned(),
        compared,
        embedding: vec![1.0, 0.0],
    }
}

fn run() -> DryRun {
    let mut written = Groups::new(1);
    written.waiting.push(find(11, 7_700_001, Vec::new()));
    let second = find(
        12,
        2,
        vec![
            compared(Candidate::Find(11), 0.41, true),
            compared(Candidate::Find(9), 0.37, false),
        ],
    );
    let near = written.near(&second, Vec::new());
    let decision = Decision::NewLesson {
        rule: "Write every new thing into the list it belongs to.".to_owned(),
        finds: vec![11],
    };
    written.take(second, decision, &near, vec![1.0, 0.0]);
    written.waiting.push(find(
        13,
        3,
        vec![
            compared(Candidate::NewLessonOfGroup(1), 0.5, false),
            compared(Candidate::Lesson(33), 0.555, false),
        ],
    ));
    DryRun {
        finds: 4,
        written,
        no_rule: vec![NoRule {
            number: 14,
            reason: "It waited for a review.".to_owned(),
        }],
        cost_usd: 0.25,
        sources: vec![FindSource {
            number: 11,
            turn_id: 7_700_311,
            session_id: 7_700_001,
        }],
        ..DryRun::default()
    }
}

#[test]
fn render_prints_each_group_with_the_distances_and_what_was_refused() {
    let text = run().render(false);
    for expected in [
        "Group 1: NEW LESSON, in project 4 only\n  Write every new thing into the list it belongs to.\n",
        "  - find 11 in project 4: Write a new thing into its list.\n    The list did not name it.\n",
        "    0.41 same    find 11: the other text\n         why\n",
        "    0.37 refused find 9: the other text\n         why\n",
        "Waiting (1): no lesson says it, and no other session",
        "    0.50 refused the new lesson of group 1: the other text\n",
        " refused lesson 33: the other text\n",
        "Without a rule (1):\n  - find 14: It waited for a review.\n",
        "Finds: 4. New lessons: 1. Lessons given evidence: 0. Waiting for a repeat: 1. Without a rule: 1. Not read: 0.\nThe model calls cost 0.2500 USD.",
    ] {
        assert!(text.contains(expected), "{expected:?} is not in:\n{text}");
    }
    assert!(!text.contains("One thing was missing"), "{text}");
}

#[test]
fn render_with_texts_prints_the_whole_find() {
    let text = run().render(true);
    assert!(
        text.contains("    | One thing was missing:\n    | the list.\n"),
        "{text}"
    );
}

#[test]
fn sources_are_in_their_own_file_and_nowhere_in_what_is_printed() -> serde_json::Result<()> {
    let run = run();
    let written = run.sources_csv() == "find,turn,session\n11,7700311,7700001\n";
    assert!(written, "the file does not name the turn and the session");
    for printed in [run.render(true), serde_json::to_string(&run)?] {
        assert!(!printed.contains("77003"), "a turn is printed");
        assert!(!printed.contains("77000"), "a session is printed");
    }
    Ok(())
}
