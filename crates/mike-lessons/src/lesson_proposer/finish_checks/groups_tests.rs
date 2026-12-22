use super::super::compare::{Decision, NearLesson};
use super::{Groups, Outcome, ReadFind, planned_group};

const NO_PROJECT: i64 = 1;
const HALL: i64 = 7;
const SHOP: i64 = 8;
const LISTED: [f32; 2] = [1.0, 0.0];
const HEARD: [f32; 2] = [0.0, 1.0];

fn find(turn_id: i64, session_id: i64, project_id: i64, embedding: [f32; 2]) -> ReadFind {
    ReadFind {
        turn_id,
        session_id,
        project_id,
        rule: format!("rule of turn {turn_id}"),
        kind: "correction".to_owned(),
        reason: format!("left out in turn {turn_id}"),
        missing: "The list did not name it.".to_owned(),
        compared: Vec::new(),
        embedding: embedding.to_vec(),
    }
}

fn stored(lesson_id: i64, project_id: i64) -> NearLesson {
    NearLesson {
        lesson_id,
        text: format!("lesson {lesson_id}"),
        project_id,
        backed_by: vec![project_id],
        shared: false,
        by_mike: true,
        distance: 0.4,
    }
}

fn give(groups: &mut Groups, find: ReadFind, stored: Vec<NearLesson>, decision: Decision) {
    let near = groups.near(&find, stored);
    let embedding = find.embedding.clone();
    groups.take(find, decision, &near, embedding);
}

fn turns(finds: &[ReadFind]) -> Vec<i64> {
    finds.iter().map(|find| find.turn_id).collect()
}

fn new_lesson(finds: &[i64]) -> Decision {
    Decision::NewLesson {
        rule: "Write a new thing into the list it belongs to.".to_owned(),
        finds: finds.to_vec(),
    }
}

#[test]
fn near_leaves_out_the_same_session_and_what_is_too_far() {
    let mut groups = Groups::new(NO_PROJECT);
    for waiting in [
        find(1, 10, HALL, LISTED),
        find(2, 11, SHOP, LISTED),
        find(3, 12, SHOP, HEARD),
    ] {
        give(&mut groups, waiting, Vec::new(), Decision::Wait);
    }
    let near = groups.near(&find(4, 10, HALL, LISTED), Vec::new());
    let seen: Vec<i64> = near.finds.iter().map(|find| find.turn_id).collect();
    assert_eq!(seen, vec![2]);
    assert_eq!(near.finds[0].left_out, "left out in turn 2");
    assert_eq!(near.lessons, vec![]);
}

#[test]
fn near_keeps_the_nearest_five_of_the_finds_and_of_the_lessons() {
    let mut groups = Groups::new(NO_PROJECT);
    for turn in 1..=7_u8 {
        let away = [1.0, f32::from(turn) / 10.0];
        let waiting = find(turn.into(), 100 + i64::from(turn), HALL, away);
        give(&mut groups, waiting, Vec::new(), Decision::Wait);
    }
    let lessons = (1..=7).map(|id| stored(id, HALL)).collect();
    let near = groups.near(&find(9, 10, HALL, LISTED), lessons);
    let seen: Vec<i64> = near.finds.iter().map(|find| find.turn_id).collect();
    assert_eq!(seen, vec![1, 2, 3, 4, 5]);
    assert_eq!(near.lessons.len(), 5);
}

#[test]
fn take_new_lesson_of_one_project_stays_there_until_a_find_of_another_joins() {
    let mut groups = Groups::new(NO_PROJECT);
    give(
        &mut groups,
        find(1, 10, HALL, LISTED),
        Vec::new(),
        Decision::Wait,
    );
    give(
        &mut groups,
        find(2, 11, HALL, LISTED),
        Vec::new(),
        new_lesson(&[1]),
    );
    assert_eq!(groups.waiting, vec![]);
    let group = &groups.groups[0];
    assert_eq!(group.outcome, Outcome::NewLesson);
    assert_eq!(turns(&group.finds), vec![1, 2]);
    assert_eq!((group.project_id, group.shared), (HALL, false));

    let joins = find(3, 12, SHOP, LISTED);
    let near = groups.near(&joins, Vec::new());
    let planned = near.lessons[0].lesson_id;
    assert_eq!(planned_group(planned), Some(0));
    assert_eq!(planned_group(33), None);
    let evidence = Decision::Evidence {
        lesson_id: planned,
        finds: Vec::new(),
    };
    groups.take(joins, evidence, &near, Vec::new());
    let group = &groups.groups[0];
    assert_eq!(
        (groups.groups.len(), turns(&group.finds)),
        (1, vec![1, 2, 3])
    );
    assert_eq!((group.shared, group.becomes_shared), (true, true));
}

#[test]
fn take_new_lesson_across_projects_is_shared() {
    let mut groups = Groups::new(NO_PROJECT);
    give(
        &mut groups,
        find(1, 10, SHOP, LISTED),
        Vec::new(),
        Decision::Wait,
    );
    give(
        &mut groups,
        find(2, 11, NO_PROJECT, LISTED),
        Vec::new(),
        new_lesson(&[1]),
    );
    let group = &groups.groups[0];
    assert_eq!((group.project_id, group.shared), (SHOP, true));
    assert!(!group.becomes_shared);
}

#[test]
fn take_evidence_for_a_stored_lesson_takes_the_like_finds_and_adds_up() {
    let mut groups = Groups::new(NO_PROJECT);
    give(
        &mut groups,
        find(1, 10, HALL, LISTED),
        Vec::new(),
        Decision::Wait,
    );
    let evidence = |finds: &[i64]| Decision::Evidence {
        lesson_id: 33,
        finds: finds.to_vec(),
    };
    give(
        &mut groups,
        find(2, 11, HALL, LISTED),
        vec![stored(33, HALL)],
        evidence(&[1]),
    );
    assert!(!groups.groups[0].shared);
    give(
        &mut groups,
        find(3, 12, SHOP, LISTED),
        vec![stored(33, HALL)],
        evidence(&[]),
    );
    let [group] = &groups.groups[..] else {
        panic!("one lesson, one group: {groups:?}");
    };
    assert_eq!(group.outcome, Outcome::EvidenceFor { lesson_id: 33 });
    assert_eq!(group.text, "lesson 33");
    assert_eq!(turns(&group.finds), vec![1, 2, 3]);
    assert!(group.becomes_shared);
    assert_eq!(groups.waiting, vec![]);
}
