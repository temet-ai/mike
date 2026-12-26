use chrono::{TimeZone, Utc};

use super::*;
use crate::lesson_relations::decide::{cite_of, cited_as};
use crate::lesson_relations::{KIND_CONTRADICTS, KIND_REFINES};

fn pair(a_text: &str, b_text: &str) -> CandidateLessonPair {
    let day = |day: u32| Utc.with_ymd_and_hms(2026, 11, day, 0, 0, 0).unwrap();
    CandidateLessonPair {
        lesson_a_id: 10,
        lesson_a_text: a_text.to_owned(),
        lesson_a_created_at: day(1),
        lesson_b_id: 20,
        lesson_b_text: b_text.to_owned(),
        lesson_b_created_at: day(5),
        distance: 0.25,
    }
}

#[test]
fn features_compare_the_newer_lesson_with_the_older_whichever_comes_first() {
    let forward = pair("Run it.", "Run it with --locked.");
    let mut back = pair("Run it with --locked.", "Run it.");
    std::mem::swap(&mut back.lesson_a_created_at, &mut back.lesson_b_created_at);
    let found = features(&forward, None);
    assert_eq!(found, features(&back, None));
    assert_eq!(found["details_only_newer"], json!(1.0));
    assert_eq!(found["closeness"], json!(0.75));
    assert_eq!(found["one_names_the_other"], json!(0.0));
}

#[test]
fn items_ask_about_the_number_only_when_it_may_be_something_else() {
    let unclear = pair("plain", "see #10");
    assert_eq!(items(&unclear, cite_of(&unclear).as_ref()).len(), 2);
    let clear = pair("plain", "see lesson 10");
    let made = items(&clear, cite_of(&clear).as_ref());
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].item_key, "pair:20/10");
    assert_eq!(made[0].features["one_names_the_other"], json!(1.0));
}

#[test]
fn effects_of_an_unrelated_pair_or_a_shadow_answer_do_nothing() {
    let pair = pair("a", "b");
    let items = items(&pair, None);
    let related = PairDecision::Relation {
        from_lesson_id: 20,
        to_lesson_id: 10,
        kind: KIND_CONTRADICTS,
        probability: 0.8,
    };
    let action = |decision: &PairDecision, in_force: bool| {
        effects(Some(decision), &pair, &items, in_force)
            .into_iter()
            .map(|e| e.action)
            .collect::<Vec<_>>()
    };
    assert_eq!(action(&related, true), [KIND_CONTRADICTS]);
    assert_ne!(action(&related, true), [KIND_REFINES]);
    assert_eq!(action(&related, false), [NOTHING_DONE]);
    assert_eq!(action(&PairDecision::Unrelated(0.9), true), [NOTHING_DONE]);
    assert!(effects(None, &pair, &items, true).is_empty());
}

#[test]
fn effects_answer_each_question_in_its_own_words() {
    let pair = pair("plain", "see #10");
    let cite = cite_of(&pair);
    let items = items(&pair, cite.as_ref());
    let said = |decision: &PairDecision| {
        effects(Some(decision), &pair, &items, true)
            .into_iter()
            .map(|e| (e.question_key, e.action, e.effective))
            .collect::<Vec<_>>()
    };
    let related = PairDecision::Relation {
        from_lesson_id: 20,
        to_lesson_id: 10,
        kind: KIND_REFINES,
        probability: 0.8,
    };
    let row = |key: &str, action: &str, effective: serde_json::Value| {
        (key.to_owned(), action.to_owned(), Some(effective))
    };
    assert_eq!(
        said(&related),
        [
            row(RELATION_KEY, KIND_REFINES, json!(KIND_REFINES)),
            row(CITES_KEY, NOTHING_DONE, json!(false)),
        ]
    );
    let cited = cite.as_ref().map(|c| cited_as(c, None, &pair));
    assert_eq!(
        cited.as_ref().map(said),
        Some(vec![
            row(RELATION_KEY, KIND_REFINES, json!(KIND_REFINES)),
            row(CITES_KEY, KIND_REFINES, json!(true)),
        ])
    );
}
