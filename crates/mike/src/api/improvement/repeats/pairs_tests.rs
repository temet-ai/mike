use std::collections::BTreeMap;

use chrono::{TimeZone, Utc};
use uuid::Uuid;

use super::super::group::star_groups;
use super::*;
use crate::llm::decisions::Answer;
use crate::repeated_asks::{MIN_SAME, questions};

fn prompt(turn_id: i64, text: &str) -> PushbackPrompt {
    PushbackPrompt {
        turn_id,
        session_id: Uuid::nil(),
        at: Utc
            .with_ymd_and_hms(2026, 10, 1 + turn_id as u32, 9, 0, 0)
            .unwrap(),
        project_path: "/p/mike".to_owned(),
        text: text.to_owned(),
        embedding: vec![1.0, 0.0],
        kind: None,
        said_before: None,
        answers_turn: None,
        asked: text.to_owned(),
    }
}

fn answer(p: f64) -> Answer {
    Answer::Noul {
        noul: p,
        confidence: None,
    }
}

#[test]
fn borderline_keeps_only_pairs_near_the_threshold_closest_first() {
    let sim = vec![
        vec![1.0, 0.84, 0.50, 0.80],
        vec![0.84, 1.0, 0.95, 0.10],
        vec![0.50, 0.95, 1.0, 0.0],
        vec![0.80, 0.10, 0.0, 1.0],
    ];
    let pairs = borderline(&sim, 0.84);
    assert_eq!(
        pairs.iter().map(|p| (p.i, p.j)).collect::<Vec<_>>(),
        vec![(0, 1), (0, 3)]
    );
}

#[test]
fn compose_gives_one_probability_per_pair() {
    let asked = Asked::answered(BTreeMap::from([
        (question_key(0), answer(0.9)),
        (question_key(1), answer(0.1)),
    ]));
    assert_eq!(compose(&asked, 2), Some(vec![Some(0.9), Some(0.1)]));
}

#[test]
fn a_probability_under_point_eight_is_a_different_request() {
    assert!((MIN_SAME - 0.8).abs() < f64::EPSILON);
    assert!((applied_score(&[Some(0.7)]) - 0.3).abs() < 1e-9);
    assert!((applied_score(&[Some(0.8), None]) - 0.8).abs() < 1e-9);
    assert!(applied_score(&[None]).abs() < 1e-9);
}

#[test]
fn compose_failed_call_gives_nothing_to_keep() {
    assert_eq!(compose(&Asked::failed_with("timeout"), 2), None);
    assert_eq!(compose(&Asked::answered(BTreeMap::new()), 2), None);
}

#[test]
fn compose_refused_pair_costs_no_answer_beside_it() {
    let asked = Asked::answered(BTreeMap::from([
        (question_key(0), answer(0.9)),
        (question_key(1), Answer::Refusal),
        (question_key(3), answer(0.2)),
    ]));
    assert_eq!(
        compose(&asked, 4),
        Some(vec![Some(0.9), None, None, Some(0.2)])
    );
}

fn kept_answer(a: &str, b: &str, same: impl Into<Option<f64>>) -> PairAnswer {
    PairAnswer {
        text_a: a.to_owned(),
        text_b: b.to_owned(),
        same: same.into(),
    }
}

fn pair(i: usize, j: usize) -> Pair {
    Pair { i, j, cosine: 0.84 }
}

#[test]
fn unanswered_leaves_out_pairs_whose_two_texts_were_judged_in_any_turn_or_order() {
    let said = [
        prompt(1, "deploy it"),
        prompt(2, "ship it"),
        prompt(3, "deploy it"),
        prompt(4, "ship it now"),
    ];
    let closest = vec![pair(0, 1), pair(1, 2), pair(0, 3), pair(2, 3)];

    let nothing_kept = Answers::default().unanswered(&said, closest.clone());
    assert_eq!(nothing_kept, [pair(0, 1), pair(0, 3)]);

    let one_kept = Answers::of(vec![kept_answer("ship it", "deploy it", 0.9)]);
    assert_eq!(one_kept.unanswered(&said, closest.clone()), [pair(0, 3)]);

    let refused = Answers::of(vec![kept_answer("ship it now", "deploy it", None)]);
    assert_eq!(refused.unanswered(&said, closest), [pair(0, 1)]);
}

#[test]
fn unanswered_never_reaches_past_the_closest_forty_pairs_of_texts() {
    let said: Vec<PushbackPrompt> = (0..12)
        .map(|n| prompt(n, &format!("message {n}")))
        .collect();
    let closest: Vec<Pair> = (0..12)
        .flat_map(|i| (i + 1..12).map(move |j| pair(i, j)))
        .collect();
    let answered = closest
        .iter()
        .take(40)
        .map(|p| kept_answer(&said[p.i].text, &said[p.j].text, 0.9))
        .collect();

    assert_eq!(
        Answers::default().unanswered(&said, closest.clone()).len(),
        CLOSEST
    );
    assert_eq!(Answers::of(answered).unanswered(&said, closest), []);
}

#[test]
fn write_into_marks_every_pair_of_the_two_texts_and_leaves_the_others() {
    let said = [
        prompt(1, "deploy it"),
        prompt(2, "ship it"),
        prompt(3, "deploy it"),
        prompt(4, "stop"),
    ];
    let mut sim = vec![vec![0.85; 4]; 4];
    Answers::of(vec![
        kept_answer("deploy it", "ship it", 0.8),
        kept_answer("stop", "ship it", 0.79),
        kept_answer("stop", "deploy it", None),
        kept_answer("deploy it", "a message no longer in the window", 0.1),
    ])
    .write_into(&said, &mut sim, 0.9);

    let row = |i: usize| sim[i].clone();
    assert_eq!(row(1), [1.0, 0.85, 1.0, APART]);
    assert_eq!(row(3), [0.85, APART, 0.85, 0.85]);
}

#[test]
fn write_into_a_yes_brings_the_messages_grouped_with_either_and_leaves_a_no() {
    let said = [
        prompt(1, "map on the left"),
        prompt(2, "the map on the left"),
        prompt(3, "chart comes first"),
        prompt(4, "the chart comes first"),
        prompt(5, "the chart comes first of the two reports"),
    ];
    let mut sim = vec![vec![0.3; 5]; 5];
    for (i, j) in [(0, 1), (2, 3), (2, 4)] {
        set_both(&mut sim, i, j, 0.9);
    }
    Answers::of(vec![
        kept_answer("map on the left", "chart comes first", 0.9),
        kept_answer(
            "map on the left",
            "the chart comes first of the two reports",
            0.1,
        ),
    ])
    .write_into(&said, &mut sim, 0.84);

    assert_eq!(sim[0], [0.3, 0.9, 1.0, 1.0, APART]);
    assert_eq!(sim[2], [1.0, 1.0, 0.3, 0.9, 0.9]);
    assert_eq!(sim[1][3], 0.3);
}

#[test]
fn write_into_a_no_brings_nobody_along_however_near_the_two_are() {
    let said = [
        prompt(1, "map on the left"),
        prompt(2, "map on the right"),
        prompt(3, "the chart belongs on the west side"),
    ];
    let mut sim = vec![vec![0.3; 3]; 3];
    set_both(&mut sim, 0, 1, 0.86);
    Answers::of(vec![
        kept_answer("map on the left", "map on the right", 0.1),
        kept_answer("map on the left", "the chart belongs on the west side", 0.9),
    ])
    .write_into(&said, &mut sim, 0.84);

    assert_eq!(star_groups(&sim, 0.84), [[0, 2]]);
}

#[test]
fn write_into_a_yes_does_not_join_messages_a_rule_told_apart() {
    let said = [
        prompt(1, "review #249"),
        prompt(2, "review it"),
        prompt(3, "review #250"),
    ];
    let mut sim = vec![vec![0.3; 3]; 3];
    set_both(&mut sim, 0, 2, APART);
    Answers::of(vec![
        kept_answer("review #249", "review it", 0.9),
        kept_answer("review #250", "review it", 0.9),
        kept_answer("review #249", "review #250", 0.9),
    ])
    .write_into(&said, &mut sim, 0.84);

    assert_eq!(sim[0][2], APART);
    assert_eq!(star_groups(&sim, 0.84), [[1, 0]]);
}

#[test]
fn an_answer_is_kept_for_the_model_that_gave_it() {
    assert_eq!(asked_question("local/a"), asked_question("local/a"));
    assert_ne!(asked_question("local/a"), asked_question("local/b"));
}

#[test]
fn write_into_a_yes_between_two_groups_made_by_answers_makes_them_one() {
    let said: Vec<PushbackPrompt> = (0..6).map(|n| prompt(n, &format!("message {n}"))).collect();
    let mut sim = vec![vec![0.3; 6]; 6];
    Answers::of(
        [(0, 1), (0, 2), (3, 4), (3, 5), (0, 3)]
            .map(|(i, j): (usize, usize)| kept_answer(&said[i].text, &said[j].text, 0.9))
            .into(),
    )
    .write_into(&said, &mut sim, 0.84);

    let sizes: Vec<usize> = star_groups(&sim, 0.84).iter().map(Vec::len).collect();
    assert_eq!(sizes, [6]);
}

#[test]
fn model_is_given_the_two_whole_texts_and_nothing_else() {
    let long = "deploy it ".repeat(150);
    let (a, b) = (prompt(1, "deploy it"), prompt(3, &long));
    assert_eq!(
        state(&[(&a, &b)]),
        json!({"pairs": [{"pair": 0, "message_a": "deploy it", "message_b": long}]})
    );
    assert!(questions(1).contains_key("pair_0"));
}
