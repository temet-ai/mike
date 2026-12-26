use serde_json::{Value, json};

use super::compose::{SessionDecision, held_by};
use super::ledger::LeftOpen;
use super::{applied, effects};

type Done = (String, String, Option<Value>, Option<String>);

fn decided(outcome: &'static str, quality: Option<f64>) -> SessionDecision {
    SessionDecision {
        outcome,
        confidence: 0.9,
        quality,
        held_back: None,
    }
}

fn done(decision: &SessionDecision, verdict: Option<i64>) -> (&'static str, Vec<Done>) {
    let effects = effects(decision, verdict);
    let mark = applied(&effects);
    let each = effects.into_iter().map(|effect| {
        let place = effect.destination.unwrap_or(effect.action);
        (
            effect.question_key,
            place,
            effect.effective,
            effect.overridden_by,
        )
    });
    (mark, each.collect())
}

fn stored(question: &str, answer: Value, held_back: Option<&str>) -> Done {
    let held_back = held_back.map(str::to_owned);
    let place = "session_verdict:7".to_owned();
    (question.to_owned(), place, Some(answer), held_back)
}

fn unused(question: &str, why: &str) -> Done {
    let why = Some(why.to_owned());
    (question.to_owned(), "none".to_owned(), None, why)
}

#[test]
fn effects_name_the_verdict_that_holds_the_answers() {
    let expected = vec![
        stored("outcome", json!("success"), None),
        stored("quality", json!(4), None),
    ];
    assert_eq!(
        done(&decided("success", Some(1.0)), Some(7)),
        ("sent", expected)
    );
}

#[test]
fn effects_of_a_held_back_success_give_what_was_stored_and_why() {
    let failing = held_by(decided("success", Some(1.0)), Some(LeftOpen::ChecksFail));
    let why = Some("the last checks failed");
    let expected = vec![
        stored("outcome", json!("partial"), why),
        stored("quality", json!(3), why),
    ];
    assert_eq!(done(&failing, Some(7)), ("sent", expected));
    let running = held_by(decided("success", Some(1.0)), Some(LeftOpen::WorkStillRuns));
    let why = "work it started still runs";
    let expected = vec![
        stored("outcome", json!("unknown"), Some(why)),
        unused("quality", why),
    ];
    assert_eq!(done(&running, Some(7)), ("sent", expected));
}

#[test]
fn effects_say_nothing_was_done_where_the_ordinary_verdict_stands() {
    let why = "ordinary_verdict";
    let expected = vec![unused("outcome", why), unused("quality", why)];
    assert_eq!(done(&decided("unknown", None), Some(7)), ("none", expected));
}

#[test]
fn effects_say_nothing_was_done_where_no_verdict_was_stored() {
    let why = "no_verdict_stored";
    let expected = vec![unused("outcome", why), unused("quality", why)];
    assert_eq!(
        done(&decided("failure", Some(0.0)), None),
        ("none", expected)
    );
}
