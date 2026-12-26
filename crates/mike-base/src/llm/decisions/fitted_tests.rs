use std::collections::BTreeMap;

use serde_json::json;

use super::fitted::{Fitted, LEARNED};
use super::learning::Learned;
use super::point::noul;
use super::record::CallResult;
use super::{Answer, DecisionRequest, DecisionResponse};
use crate::llm::{CallUsage, LlmError};

fn yes(p: f64) -> Answer {
    Answer::Noul {
        noul: p,
        confidence: None,
    }
}

fn fit(p: f64, decides: bool) -> Learned {
    Learned {
        answer: yes(p),
        text: (p >= 0.5).to_string(),
        confidence: p.max(1.0 - p),
        decides,
        set_aside_by: (!decides).then_some("not_sure_enough"),
        chances: BTreeMap::from([("true".to_owned(), p), ("false".to_owned(), 1.0 - p)]),
        artifact_id: 7,
        digest: "d7".to_owned(),
    }
}

fn fitted(fits: &[(&str, f64, bool)]) -> Fitted {
    Fitted::given(
        fits.iter()
            .map(|(key, p, decides)| ((*key).to_owned(), fit(*p, *decides)))
            .collect(),
    )
}

fn request() -> DecisionRequest {
    DecisionRequest {
        model: "local/small-1".to_owned(),
        state: json!({ "a": 1 }),
        questions: ["one", "two"]
            .map(|key| (key.to_owned(), noul("So?", "y", "n")))
            .into(),
    }
}

fn from_model(answers: BTreeMap<String, Answer>) -> DecisionResponse {
    DecisionResponse {
        model: "local/small-1".to_owned(),
        answers,
        usage: CallUsage::default(),
    }
}

#[test]
fn partial_fits_keep_the_whole_model_call_and_preserve_the_original_answers() {
    let some = fitted(&[("one", 0.9, true), ("two", 0.6, false)]);
    let asked = request();
    assert!(!some.answers_all(&asked.questions));
    let reply = from_model(BTreeMap::from([
        ("one".to_owned(), yes(0.4)),
        ("two".to_owned(), yes(0.2)),
    ]));
    let (body, call, result) = some.after_fallback(
        (json!(asked), CallResult::default(), Ok(reply)),
        asked.questions.len(),
        std::time::Duration::from_micros(25),
    );
    assert_eq!(body["questions"], json!(asked.questions));
    let timing = call.usage.unwrap_or_default();
    assert_eq!(timing["fit_timing"]["remaining"], 2);
    assert_eq!(timing["fit_timing"]["decided"], 1);
    assert_eq!(timing["fit_timing"]["full_fallback"], true);
    let recorded = some.rows();
    let original = recorded.iter().find(|row| row.method == "local_model");
    assert_eq!(
        original.map(|row| (
            row.question_key.as_str(),
            row.decides,
            row.answer.as_deref()
        )),
        Some(("one", false, Some("false")))
    );
    assert_eq!(recorded.iter().filter(|row| row.decides).count(), 1);
    let answers = result.map(|response| response.answers).unwrap_or_default();
    assert_eq!(
        answers["one"],
        yes(0.9),
        "the caller gets the measured chance"
    );
    assert_eq!(
        answers["two"],
        yes(0.2),
        "a fit that is not sure never decides"
    );
    assert_eq!(call.answers, serde_json::to_value(&answers).ok());
}

#[test]
fn a_decision_fitted_models_answer_whole_names_them_and_no_model() {
    let all = fitted(&[("one", 0.9, true), ("two", 0.1, true)]);
    let asked = request();
    assert!(all.answers_all(&asked.questions));
    let (_, call, result) = all.alone(&asked);
    assert_eq!(call.outcome, "ok");
    assert_eq!(call.served_model.as_deref(), Some(LEARNED));
    assert_eq!(result.map(|response| response.answers.len()).ok(), Some(2));
    assert!(!Fitted::default().answers_all(&BTreeMap::new()));
}

#[test]
fn a_model_that_fails_leaves_the_fitted_answers_and_the_failure() {
    let some = fitted(&[("one", 0.9, true)]);
    let (_, _, result) = some.beside((
        json!({}),
        CallResult::default(),
        Err::<DecisionResponse, _>(LlmError::Timeout),
    ));
    assert!(matches!(result, Err(LlmError::Timeout)));
    assert_eq!(some.answers().keys().collect::<Vec<_>>(), ["one"]);
}

#[test]
fn every_fit_is_kept_beside_the_answer_and_only_the_sure_one_decides() {
    let rows = fitted(&[("one", 0.9, true), ("two", 0.4, false)]).rows();
    let kept: Vec<_> = rows
        .iter()
        .map(|row| {
            (
                row.question_key.as_str(),
                row.method,
                row.decides,
                row.answer.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        kept,
        [
            ("one", "learned", true, Some("true")),
            ("two", "learned", false, Some("false"))
        ]
    );
    assert!(rows.iter().all(|row| row.artifact_id == Some(7)));
}
