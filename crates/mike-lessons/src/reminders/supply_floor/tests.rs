use std::collections::BTreeMap;

use super::compose::{Supply, compose};
use super::decided::{Decided, Remembered};
use super::questions::{key, questions, situation_key};
use super::state::state;
use super::{Candidate, decided, is_held};
use crate::lesson_delivery::prompt_context::PromptContext;
use crate::llm::decisions::Answer;
use crate::llm::decisions::point::Asked;

fn lesson(id: i64, text: &str) -> Candidate<'_> {
    Candidate {
        id,
        kind: "correction",
        text,
        situational: false,
        topic_line: false,
    }
}

fn numbered(ids: &[i64]) -> Vec<Candidate<'static>> {
    ids.iter().map(|id| lesson(*id, "a rule")).collect()
}

fn answered(pairs: &[(i64, f64)]) -> Asked {
    Asked::answered(
        pairs
            .iter()
            .map(|(id, p)| {
                (
                    key(*id),
                    Answer::Noul {
                        noul: *p,
                        confidence: None,
                    },
                )
            })
            .collect::<BTreeMap<_, _>>(),
    )
}

#[test]
fn compose_splits_lessons_at_the_floor() {
    let supply = compose(
        &answered(&[(1, 0.9), (2, 0.2), (3, 0.5)]),
        &numbered(&[1, 2, 3]),
    );
    let Some(supply) = supply else {
        panic!("no supply");
    };
    assert_eq!(supply.keep, vec![1, 3]);
    assert_eq!(supply.hold, vec![2]);
}

#[test]
fn compose_failed_ask_is_none_so_every_lesson_is_supplied_as_today() {
    assert!(compose(&Asked::failed_with("timeout"), &numbered(&[1, 2])).is_none());
}

#[test]
fn compose_missing_answer_is_none() {
    assert!(compose(&answered(&[(1, 0.9)]), &numbered(&[1, 2])).is_none());
}

#[test]
fn questions_ask_one_question_per_lesson() {
    let a = lesson(7, "use scripts/cx");
    let b = lesson(9, "never cargo clean");
    let asked = questions(&[a, b]);
    assert!(asked.contains_key("lesson_7") && asked.contains_key("lesson_9"));
}

#[test]
fn state_caps_the_lesson_text_and_keeps_the_context_end() {
    let body = "w".repeat(5_000);
    let long = lesson(1, &body);
    let context = format!("{}NOW EDITING THE PARSER", "c".repeat(4_000));
    let s = state(&context, &PromptContext::default(), &[long]);
    assert_eq!(s["lessons"]["1"]["text"].as_str().map(str::len), Some(700));
    assert!(
        s["task"]
            .as_str()
            .unwrap_or_default()
            .ends_with("NOW EDITING THE PARSER")
    );
}

#[test]
fn state_sends_the_operators_words_without_reminders_notifications_or_mail() {
    let context = "use the script\n\n<system-reminder>lesson text</system-reminder>\n[mike-mail:1] Mail from session 3f2a.\nThis is a peer's message.\n\n<task-notification>done</task-notification>then deploy";
    let s = state(context, &PromptContext::default(), &[lesson(1, "x")]);
    assert_eq!(s["task"], "use the script\n\nthen deploy");
    assert!(s.get("last_assistant_action").is_none());
}

#[test]
fn state_carries_the_earlier_ask_and_the_end_of_the_assistant_action() {
    let action = format!("{}RAN THE DEPLOY", "a".repeat(900));
    let earlier = PromptContext::from_turn("build it", &action);
    let s = state("deploy it", &earlier, &[lesson(1, "x")]);
    assert_eq!(s["earlier_ask"], "build it");
    let sent = s["last_assistant_action"].as_str().unwrap_or_default();
    assert_eq!(sent.chars().count(), 600);
    assert!(sent.ends_with("RAN THE DEPLOY"));
    let none = state("deploy it", &PromptContext::default(), &[lesson(1, "x")]);
    assert!(none.get("last_assistant_action").is_none());
    assert!(none.get("earlier_ask").is_none());
}

#[test]
fn held_lessons_are_remembered_per_session() {
    let held = Remembered {
        lesson_id: 41,
        decision: Decided::Held,
        asked: None,
        assignment: None,
        near: Some(0.30),
    };
    decided::remember("supply-floor-test-session", 0, [held]);
    assert!(is_held("supply-floor-test-session", 41));
    assert!(!is_held("supply-floor-test-session", 42));
    assert!(!is_held("another-session", 41));
}

#[test]
fn a_lesson_that_only_a_fit_sent_is_asked_about_when_the_fit_no_longer_decides() {
    let session = "supply-floor-kept-by-fit";
    decided::remember(
        session,
        0,
        [41, 42].map(|lesson_id| Remembered {
            lesson_id,
            decision: if lesson_id == 41 {
                Decided::KeptByFit
            } else {
                Decided::Sent
            },
            asked: None,
            assignment: None,
            near: None,
        }),
    );
    assert_eq!(decided::decision(session, 41), None);
    assert!(decided::is_kept_by_a_fit(session, 0, 41));
    assert_eq!(decided::decision(session, 42), Some(Decided::Sent));
    assert!(!decided::is_kept_by_a_fit(session, 0, 42));
}

fn noul(noul: f64) -> Answer {
    Answer::Noul {
        noul,
        confidence: None,
    }
}

#[test]
fn compose_lesson_whose_situation_has_not_come_up_is_not_kept() {
    let mut lessons = numbered(&[1, 2, 3, 4, 5]);
    for lesson in &mut lessons[1..] {
        lesson.situational = true;
    }
    let mut answers: BTreeMap<String, Answer> = [1, 2, 3, 5]
        .into_iter()
        .map(|id| (key(id), noul(0.9)))
        .collect();
    answers.insert(key(4), noul(0.2));
    for (id, met) in [(2, 0.35), (3, 0.34), (4, 0.9)] {
        answers.insert(situation_key(id), noul(met));
    }
    let Some(supply) = compose(&Asked::answered(answers), &lessons) else {
        panic!("no supply");
    };
    assert_eq!(supply.keep, [1, 2]);
    assert_eq!(supply.not_yet, [3]);
    assert_eq!(supply.hold, [4], "it is about other work");
    assert_eq!(supply.no_answer, [5]);
    assert_eq!(supply.json()["hold"], serde_json::json!([4]));
    assert!(supply.json().get("no_room").is_none());
    let full = Supply {
        no_room: vec![6],
        ..supply
    };
    assert_eq!(full.json()["no_room"], serde_json::json!([6]));
}

#[test]
fn questions_ask_about_the_situation_of_a_situational_lesson_only() {
    let mut lessons = numbered(&[7, 9]);
    lessons[1].situational = true;
    let asked: Vec<String> = questions(&lessons).into_keys().collect();
    assert_eq!(asked, ["lesson_7", "lesson_9", "situation_9"]);
}

#[test]
fn state_long_task_keeps_its_start_and_its_end() {
    let sent =
        |task: &str| state(task, &PromptContext::default(), &[lesson(1, "x")])["task"].clone();
    let whole = format!("FIRST{}LAST", "m".repeat(2_991));
    assert_eq!(sent(&whole), whole);
    let long = format!("FIRST{}LAST", "m".repeat(9_000));
    let cut = sent(&long);
    let cut = cut.as_str().unwrap_or_default();
    assert!(cut.starts_with("FIRST") && cut.ends_with("LAST"));
    assert!(cut.contains("the middle of the task is cut here"));
    assert!(cut.chars().count() < 3_100);
}

#[test]
fn a_hold_is_open_again_once_a_prompt_matches_the_lesson_much_better() {
    let held = |near| Remembered {
        lesson_id: 41,
        decision: Decided::Held,
        asked: None,
        assignment: None,
        near,
    };
    let overtaken = |session: &str, near, now| {
        decided::remember(session, 0, [held(near)]);
        decided::hold(session, 41).map(|hold| hold.is_overtaken_by(now))
    };
    assert_eq!(overtaken("rise-small", Some(0.30), Some(0.39)), Some(false));
    assert_eq!(overtaken("rise-big", Some(0.30), Some(0.41)), Some(true));
    assert_eq!(overtaken("rise-unknown", None, Some(0.9)), Some(false));
    assert_eq!(overtaken("rise-unread", Some(0.30), None), Some(false));
}
