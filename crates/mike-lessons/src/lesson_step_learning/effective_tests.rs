use serde_json::json;

use super::*;
use crate::llm::decisions::learning::axis_of;
use crate::llm::decisions::learning::reading::THIS_QUESTION;
use crate::reminders::supply_floor::questions::situation_key;
use crate::reminders::supply_floor::step::{ABOUT_IT_FROM, key};

fn noul(chance: f64) -> Answer {
    Answer::Noul {
        noul: chance,
        confidence: None,
    }
}

#[test]
fn a_lesson_goes_out_from_the_cut_off_of_the_live_question() {
    let said = |chance| {
        effective_step(
            &BTreeMap::from([(key(7), noul(chance))]),
            &json!({ THIS_QUESTION: key(7) }),
        )
    };
    assert_eq!(said(ABOUT_IT_FROM).as_deref(), Some("true"));
    assert_eq!(said(ABOUT_IT_FROM - 0.01).as_deref(), Some("false"));
}

#[test]
fn a_step_near_several_lessons_is_read_for_the_lesson_it_was_kept_for() {
    let step = BTreeMap::from([(key(7), noul(0.9)), (key(12), noul(0.1))]);
    let said = |lesson| effective_step(&step, &json!({ THIS_QUESTION: key(lesson) }));
    assert_eq!(said(7).as_deref(), Some("true"));
    assert_eq!(said(12).as_deref(), Some("false"));
    assert_eq!(effective_step(&step, &json!({})), None);
}

#[test]
fn a_lesson_without_an_answer_was_neither_sent_nor_held() {
    let refused = BTreeMap::from([(key(7), Answer::Refusal)]);
    assert_eq!(effective_step(&refused, &json!({})), None);
}

#[test]
fn the_composer_reads_the_question_that_is_asked_live() {
    assert_eq!(axis_of(&key(7)), AXIS);
}

#[test]
fn a_situation_comes_up_from_the_cut_off_of_the_live_question() {
    let asked = situation_key(7);
    let said = |chance| {
        effective_situation(
            &BTreeMap::from([(asked.clone(), noul(chance))]),
            &json!({ THIS_QUESTION: asked }),
        )
    };
    assert_eq!(said(COMES_UP_AT).as_deref(), Some("true"));
    assert_eq!(said(COMES_UP_AT - 0.01).as_deref(), Some("false"));
    assert_eq!(axis_of(&asked), SITUATION_AXIS);
}

#[test]
fn a_lesson_is_about_the_work_from_the_floor_of_the_live_question() {
    let asked = crate::reminders::supply_floor::questions::key(7);
    let said = |chance| {
        effective_about(
            &BTreeMap::from([(asked.clone(), noul(chance))]),
            &json!({ THIS_QUESTION: asked }),
        )
    };
    assert_eq!(said(FLOOR).as_deref(), Some("true"));
    assert_eq!(said(FLOOR - 0.01).as_deref(), Some("false"));
    assert_eq!(axis_of(&asked), ABOUT_AXIS);
}
