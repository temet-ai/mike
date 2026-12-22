use chrono::Utc;

use super::{Groups, Outcome, ReadFind, STORED_IDS_END, StoredLesson};
use crate::lesson_proposer::relate::{WriteAction, WriteTimeVerdict};
use crate::store::persistence::lessons::write_time::{NeighbourLesson, PlannedRelation};

const GUIDE: [f32; 2] = [1.0, 0.0];
const TESTS: [f32; 2] = [0.0, 1.0];

fn find(turn_id: i64, session_id: i64, embedding: [f32; 2]) -> ReadFind {
    ReadFind {
        turn_id,
        session_id,
        project_id: 1,
        rule: format!("rule of turn {turn_id}"),
        kind: "correction".to_owned(),
        reason: "the guide was not updated".to_owned(),
        missing: "I had not updated the guide.".to_owned(),
        embedding: embedding.to_vec(),
    }
}

fn stored(id: i64) -> NeighbourLesson {
    NeighbourLesson {
        id,
        text: format!("lesson {id}"),
        distance: 0.2,
        source: "judge".to_owned(),
        created_at: Utc::now(),
        source_turn_id: None,
        session_id: None,
    }
}

fn verdict(action: WriteAction, replaced: &[i64]) -> WriteTimeVerdict {
    WriteTimeVerdict {
        action,
        relations: replaced
            .iter()
            .map(|id| PlannedRelation {
                to_lesson_id: *id,
                kind: "supersedes".to_owned(),
                distance: 0.1,
                rationale: String::new(),
                evidence: serde_json::json!({}),
            })
            .collect(),
        ..WriteTimeVerdict::store()
    }
}

fn turns(finds: &[ReadFind]) -> Vec<i64> {
    finds.iter().map(|find| find.turn_id).collect()
}

fn one_lesson() -> Groups {
    let mut groups = Groups::default();
    let guide = find(1, 10, GUIDE);
    groups.write(guide, &WriteTimeVerdict::store(), &[], GUIDE.to_vec());
    groups
}

#[test]
fn left_out_before_only_another_session_of_the_project_counts() {
    let mut groups = Groups::default();
    groups.wait(find(1, 10, GUIDE));
    assert!(groups.left_out_before(&find(2, 11, GUIDE)));
    assert!(!groups.left_out_before(&find(2, 10, GUIDE)));
    assert!(!groups.left_out_before(&find(2, 11, TESTS)));
    let elsewhere = ReadFind {
        project_id: 2,
        ..find(2, 11, GUIDE)
    };
    assert!(!groups.left_out_before(&elsewhere));
}

#[test]
fn write_a_new_lesson_takes_every_like_find_that_waited() {
    let mut groups = Groups::default();
    for waiting in [find(1, 10, GUIDE), find(2, 10, TESTS), find(3, 11, GUIDE)] {
        groups.wait(waiting);
    }
    groups.write(
        find(4, 11, GUIDE),
        &WriteTimeVerdict::store(),
        &[],
        GUIDE.to_vec(),
    );
    assert_eq!(turns(&groups.waiting), vec![2]);
    assert_eq!(turns(&groups.groups[0].finds), vec![1, 3, 4]);
    assert_eq!(
        groups.groups[0].outcome,
        Outcome::NewLesson {
            text: "rule of turn 4".to_owned(),
            replaces: Vec::new()
        }
    );
}

#[test]
fn write_two_finds_for_one_stored_lesson_makes_one_group() {
    let mut groups = Groups::default();
    let skip = verdict(WriteAction::Skip { target: 9 }, &[]);
    for turn in [1, 2] {
        groups.write(find(turn, turn, GUIDE), &skip, &[stored(9)], GUIDE.to_vec());
    }
    assert_eq!(groups.groups.len(), 1);
    assert_eq!(turns(&groups.groups[0].finds), vec![1, 2]);
    assert_eq!(
        groups.groups[0].outcome,
        Outcome::EvidenceFor(StoredLesson {
            lesson_id: 9,
            text: "lesson 9".to_owned()
        })
    );
}

#[test]
fn write_a_find_a_file_already_covers_leaves_the_others_waiting() {
    let mut groups = Groups::default();
    groups.wait(find(1, 10, GUIDE));
    let covered_by = "AGENTS.md".to_owned();
    let discard = verdict(WriteAction::Discard { covered_by }, &[]);
    groups.write(find(2, 11, GUIDE), &discard, &[], GUIDE.to_vec());
    assert_eq!(turns(&groups.waiting), vec![1]);
    assert_eq!(turns(&groups.groups[0].finds), vec![2]);
}

#[test]
fn nearest_a_lesson_this_run_would_write_is_found_like_a_stored_one() {
    let mut groups = one_lesson();
    let next = find(2, 11, GUIDE);
    let near = groups.nearest(&next, vec![stored(9)]);
    let ids: Vec<_> = near.iter().map(|lesson| lesson.id).collect();
    assert_eq!(ids, vec![STORED_IDS_END + 1, 9]);
    assert!(groups.nearest(&find(2, 11, TESTS), Vec::new()).is_empty());

    let skip = verdict(WriteAction::Skip { target: near[0].id }, &[]);
    groups.write(next, &skip, &near, GUIDE.to_vec());
    assert_eq!(turns(&groups.groups[0].finds), vec![1, 2]);
}

#[test]
fn write_a_replacement_takes_over_the_lessons_it_replaces() {
    let mut groups = one_lesson();
    let next = find(2, 11, GUIDE);
    let near = groups.nearest(&next, vec![stored(9)]);
    let action = WriteAction::Replace {
        replacement: "one rule for both".to_owned(),
    };
    groups.write(
        next,
        &verdict(action, &[near[0].id, 9]),
        &near,
        GUIDE.to_vec(),
    );
    assert_eq!(groups.groups.len(), 1);
    assert_eq!(turns(&groups.groups[0].finds), vec![2, 1]);
    assert_eq!(
        groups.groups[0].outcome,
        Outcome::NewLesson {
            text: "one rule for both".to_owned(),
            replaces: vec![StoredLesson {
                lesson_id: 9,
                text: "lesson 9".to_owned()
            }]
        }
    );
    let later = groups.nearest(&find(3, 12, GUIDE), vec![stored(9)]);
    let ids: Vec<_> = later.iter().map(|lesson| lesson.id).collect();
    assert_eq!(ids, vec![STORED_IDS_END + 2]);
}
