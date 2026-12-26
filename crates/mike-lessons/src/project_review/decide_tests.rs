use std::collections::HashMap;

use super::*;
use crate::project_review::assessment::{Assessment, Counts};
use crate::project_review::carries::Carried;
use crate::project_review::evidence::{Material, Verdict};
use crate::project_review::prompt::{FindingAnswer, Review};
use crate::project_review::questions::OpenQuestion;
use crate::project_review::test_support::decision;

fn weak(id: i64) -> Lesson {
    Lesson {
        id,
        revision: 1,
        text: format!("Text of {id}."),
        source: "judge".to_owned(),
        active: true,
        own: true,
        counts: Counts::from([12, 0, 0, 0, 12]),
        rewordings: 0,
        in_rules_file: false,
        reach: "any".to_owned(),
        replaces: None,
        last: None,
    }
}

fn input() -> Input {
    let last = Assessment {
        findings: vec![Finding {
            id: 4,
            ..Finding::new("own", "")
        }],
        ..Assessment::default()
    };
    Input {
        project: "p".to_owned(),
        last,
        material: Material {
            verdicts: (1..=4)
                .map(|id| Verdict {
                    item_id: 100 + id,
                    judged_at: chrono::DateTime::UNIX_EPOCH,
                    lesson_id: id,
                    label: "ignored".to_owned(),
                    rationale: String::new(),
                    revised: false,
                    waiting: 4,
                })
                .collect(),
            lessons: (1..=5).map(|id| (id, weak(id))).collect::<HashMap<_, _>>(),
            repeats: vec![(4, 5)],
        },
        questions: vec![OpenQuestion {
            id: 7,
            lesson_id: 1,
            question: "Does it?".to_owned(),
            waits_for: "more".to_owned(),
            evidence: vec![55],
            source_project: None,
            last_shown_by: None,
        }],
        carried: vec![Carried {
            checkpoint_id: 3,
            project: "merged".to_owned(),
            version: 2,
            findings: vec![Finding::new("theirs", "in full")],
        }],
        files: Vec::new(),
        max_chars: 200,
    }
}

fn read(answer: Answer) -> anyhow::Result<Decided> {
    let input = input();
    match input.review() {
        Review::Ask(request) => Ok(decide(answer, &input, &request)),
        Review::NothingToAsk { .. } => anyhow::bail!("there was something to ask"),
    }
}

#[test]
fn names_that_were_not_in_the_request_are_dropped_and_counted() -> anyhow::Result<()> {
    let mut keep = decision(1, Decision::Keep);
    keep.evidence = vec![101, 101, 999];
    let settled = |question, evidence| QuestionAnswer {
        question,
        answer: "yes".to_owned(),
        evidence,
    };
    let decided = read(Answer {
        lessons: vec![
            keep,
            decision(1, Decision::Watch),
            decision(77, Decision::Keep),
        ],
        answered: vec![
            settled(7, vec![999]),
            settled(7, vec![55]),
            settled(8, vec![55]),
        ],
        standing: vec!["F4".into(), "F5".into(), "M1".into(), "M2".into()],
        findings: Vec::new(),
    })?;
    assert_eq!(decided.entries.len(), 1);
    assert_eq!(decided.entries[0].evidence, [101]);
    assert_eq!(decided.settled.len(), 1);
    assert_eq!(decided.standing, [4]);
    assert_eq!(decided.findings[0].detail, "in full");
    assert_eq!(decided.findings[0].project.as_deref(), Some("merged"));
    assert_eq!(decided.dropped, 8);
    Ok(())
}

#[test]
fn a_rewording_that_may_not_be_applied_becomes_a_finding() -> anyhow::Result<()> {
    let reword = |id, text: &str| LessonAnswer {
        text: text.to_owned(),
        ..decision(id, Decision::Reword)
    };
    let decided = read(Answer {
        lessons: vec![
            reword(1, &"too long ".repeat(60)),
            reword(2, "When you test, run one test."),
            reword(3, "When you push, rebase first."),
            reword(4, "When you merge, tag it."),
        ],
        ..Answer::default()
    })?;
    let applied: Vec<i64> = decided.rewordings.iter().map(|r| r.lesson.id).collect();
    assert_eq!(applied, [2, 3]);
    assert_eq!(decided.findings.len(), 2);
    let entries: Vec<_> = decided.entries.iter().map(|e| (e.id, e.decision)).collect();
    assert_eq!(entries, [(1, Decision::Keep), (4, Decision::Watch)]);
    Ok(())
}

#[test]
fn a_question_is_opened_once_for_a_lesson_and_blank_findings_are_left_out() -> anyhow::Result<()> {
    let watch = |id, question: &str| LessonAnswer {
        question: question.to_owned(),
        ..decision(id, Decision::Watch)
    };
    let decided = read(Answer {
        lessons: vec![watch(1, "Again?"), watch(2, "New?"), watch(3, " ")],
        findings: vec![FindingAnswer {
            point: " ".to_owned(),
            detail: "x".to_owned(),
        }],
        ..Answer::default()
    })?;
    assert_eq!(decided.entries.len(), 3);
    let opened: Vec<i64> = decided.opened.iter().map(|q| q.lesson_id).collect();
    assert_eq!(opened, [2]);
    assert!(decided.findings.is_empty());
    Ok(())
}

#[test]
fn rules_file_lesson_is_taken_out_whether_or_not_a_text_came_with_it() -> anyhow::Result<()> {
    let mut input = input();
    for lesson in input.material.lessons.values_mut() {
        lesson.in_rules_file = true;
    }
    if let Some(used) = input.material.lessons.get_mut(&4) {
        used.counts = Counts::from([12, 6, 0, 0, 6]);
    }
    let mut lessons: Vec<LessonAnswer> = (1..=4).map(|id| decision(id, Decision::Reword)).collect();
    lessons[0].text = "When it fits, do it.".to_owned();
    let Review::Ask(request) = input.review() else {
        anyhow::bail!("there was something to ask");
    };
    assert!(
        request
            .user
            .contains("in the rules file; reword takes it out")
    );
    let answer = Answer {
        lessons,
        ..Answer::default()
    };
    let decided = decide(answer, &input, &request);
    let taken: Vec<i64> = decided.taken_out.iter().map(|out| out.lesson.id).collect();
    assert_eq!(taken, [1, 2, 3], "it does not count toward two rewordings");
    assert!(decided.rewordings.is_empty());
    let refused: Vec<&str> = decided.findings.iter().map(|f| f.point.as_str()).collect();
    assert_eq!(refused.len(), 1);
    assert!(refused[0].starts_with("L4 should leave the rules file"));
    assert_eq!(decided.entries.len(), 1);
    Ok(())
}

fn join(id: i64, with: i64, text: &str) -> LessonAnswer {
    LessonAnswer {
        with,
        text: text.to_owned(),
        ..decision(id, Decision::Join)
    }
}

#[test]
fn two_lessons_are_joined_once_and_the_other_needs_no_decision() -> anyhow::Result<()> {
    let text = "When you test, run one test.";
    let decided = read(Answer {
        lessons: vec![
            decision(2, Decision::Keep),
            join(1, 2, text),
            join(2, 1, text),
            join(4, 5, "When you push, rebase first."),
        ],
        ..Answer::default()
    })?;
    let joined: Vec<(i64, Option<i64>)> = decided
        .rewordings
        .iter()
        .map(|r| (r.lesson.id, r.joined.as_ref().map(|other| other.id)))
        .collect();
    assert_eq!(joined, [(1, Some(2)), (4, Some(5))]);
    assert!(decided.entries.is_empty(), "{:?}", decided.entries);
    assert_eq!(decided.dropped, 2);
    Ok(())
}

#[test]
fn a_join_with_a_lesson_whose_text_was_not_shown_is_watched_instead() -> anyhow::Result<()> {
    let decided = read(Answer {
        lessons: vec![
            join(1, 5, "When you test, run one test."),
            join(2, 77, "When you push, rebase first."),
            join(3, 3, "When you merge, tag it."),
        ],
        ..Answer::default()
    })?;
    assert!(decided.rewordings.is_empty());
    let entries: Vec<_> = decided.entries.iter().map(|e| (e.id, e.decision)).collect();
    let watched = |id| (id, Decision::Watch);
    assert_eq!(entries, [watched(1), watched(2), watched(3)]);
    Ok(())
}

#[test]
fn a_join_of_lessons_for_different_sessions_becomes_a_finding() -> anyhow::Result<()> {
    let mut input = input();
    if let Some(other) = input.material.lessons.get_mut(&2) {
        other.reach = "operator".to_owned();
    }
    let Review::Ask(request) = input.review() else {
        anyhow::bail!("there was something to ask");
    };
    let answer = Answer {
        lessons: vec![join(1, 2, "When you test, run one test.")],
        ..Answer::default()
    };
    let decided = decide(answer, &input, &request);
    assert!(decided.rewordings.is_empty());
    assert!(
        decided.findings[0]
            .point
            .starts_with("L1 and L2 should be joined")
    );
    let entries: Vec<_> = decided.entries.iter().map(|e| (e.id, e.decision)).collect();
    assert_eq!(entries, [(1, Decision::Keep), (2, Decision::Watch)]);
    Ok(())
}
