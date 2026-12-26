use chrono::Duration;

use super::*;
use crate::llm::decisions::view::Trace;

fn full(answers: Value, labels: Vec<OldLabel>) -> RecordFull {
    RecordFull {
        id: 7,
        point: "mail_reply_link".to_owned(),
        at: DateTime::UNIX_EPOCH,
        mode: "on".to_owned(),
        question_set: "mail_reply_link_v1".to_owned(),
        model_requested: "local/small-1".to_owned(),
        served_model: None,
        outcome: "ok".to_owned(),
        error: None,
        latency_ms: Some(400),
        thresholds: json!({}),
        state: json!({"reply": "thanks"}),
        questions: json!({}),
        answers: Some(answers),
        composed: None,
        applied: Some("chosen".to_owned()),
        session_uuid: None,
        session_title: None,
        operator_turn_id: None,
        request_id: None,
        message_uuid: None,
        commit_sha: None,
        fleet_run_id: None,
        seat: None,
        machine: None,
        text_held: None,
        labels: sqlx::types::Json(labels),
    }
}

fn which() -> Value {
    json!({"which": {"type": "choice", "choice": "m1", "probabilities": {"m1": 0.7, "none": 0.3}}})
}

fn label(writer: &str, right: bool) -> OldLabel {
    OldLabel {
        writer: writer.to_owned(),
        source: "a_source".to_owned(),
        right,
        detail: json!({}),
        at: DateTime::UNIX_EPOCH + Duration::hours(1),
    }
}

fn trace(item: Value) -> Result<Trace, serde_json::Error> {
    serde_json::from_value(json!({
        "missing": ["the sender"], "cut": [], "sources": [], "items": [item],
        "uses_of_the_call": []
    }))
}

#[test]
fn every_answer_type_has_its_words_and_the_share_of_the_answer_given() {
    let said = |answer: Value| answer_text(&answer);
    assert_eq!(
        said(json!({"noul": 0.75})),
        Some(("true".to_owned(), Some(0.75)))
    );
    assert_eq!(
        said(json!({"noul": 0.25})),
        Some(("false".to_owned(), Some(0.75)))
    );
    assert_eq!(
        said(which()["which"].clone()),
        Some(("m1".to_owned(), Some(0.7)))
    );
    assert_eq!(said(json!({"score": 3.0})), Some(("3".to_owned(), None)));
    assert_eq!(said(json!({"type": "refusal"})), None);
}

#[test]
fn a_record_from_before_the_trace_says_that_nothing_was_noted() {
    let shown = detail_of(
        full(which(), vec![label("claude", false)]),
        None,
        Vec::new(),
    );
    assert_eq!((shown.missing, shown.cut), (None, None));
    assert_eq!(shown.items.len(), 1);
    assert_eq!(shown.items[0].model_answer.as_deref(), Some("m1"));
    assert_eq!(shown.items[0].used, None);
    assert_eq!(shown.line.model, "small-1");
    let evidence = shown.line.evidence.as_ref();
    assert_eq!(
        evidence.map(|e| (e.group, e.verdict)),
        Some(("agreement", "wrong"))
    );
}

#[test]
fn an_overridden_answer_keeps_both_words_and_proof_stands_before_a_clue()
-> Result<(), serde_json::Error> {
    let found = trace(json!({
        "question_key": "which", "item": "message:9", "left_out_by": null, "score": null,
        "answers": [
            {"method": "local_model", "decides": true, "answer": "m1", "probability": 0.7, "artifact_id": null},
            {"method": "learned", "decides": false, "answer": "none", "probability": 0.8, "artifact_id": 3}
        ],
        "uses": [{
            "consumer": "mail", "action": "linked", "effective": "none",
            "overridden_by": "explicit_reference", "destination": "message:4", "status": "delivered",
            "receipt": "message:4", "failure": null, "delivered_at": "2026-12-26T10:00:00Z"
        }],
        "later": [
            {"state": "settled", "value": "none", "writer": "session", "source": "explicit_parent",
             "at": "2026-12-26T10:00:00Z", "detail": {}, "proven": true},
            {"state": "unknown", "value": null, "writer": "session", "source": "asker_followed_up",
             "at": "2026-12-26T11:00:00Z", "detail": {}, "proven": false}
        ]
    }))?;
    let shown = detail_of(
        full(which(), vec![label("session", true)]),
        Some(found),
        Vec::new(),
    );
    assert_eq!(
        shown.missing.as_deref(),
        Some(&["the sender".to_owned()][..])
    );
    let item = &shown.items[0];
    assert_eq!(item.model_answer.as_deref(), Some("m1"));
    assert_eq!(item.used.as_deref(), Some("none"));
    assert_eq!(item.changed_because.as_deref(), Some("explicit reference"));
    assert_eq!(item.compared[0].method, "learned");
    assert_eq!(item.method.as_deref(), Some("local_model"));
    let evidence = shown.line.evidence.as_ref();
    assert_eq!(
        evidence.map(|e| (e.group, e.verdict)),
        Some(("proven", "wrong"))
    );
    assert_eq!(shown.later[0].verdict, None);
    Ok(())
}

#[test]
fn a_candidate_a_filter_dropped_is_not_shown_as_a_question_asked() -> Result<(), serde_json::Error>
{
    let found = trace(json!({
        "question_key": "which_2", "item": "message:2", "left_out_by": "too_old", "score": 0.2,
        "answers": [], "uses": [], "later": []
    }))?;
    let shown = detail_of(full(which(), Vec::new()), Some(found), Vec::new());
    assert_eq!(shown.not_offered[0].by, "too old");
    assert_eq!(shown.items.len(), 1);
    assert_eq!(shown.items[0].question_key, "which");
    Ok(())
}
