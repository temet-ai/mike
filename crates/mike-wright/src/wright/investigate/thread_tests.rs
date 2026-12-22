use chrono::Utc;
use serde_json::{Value, json};
use sqlx::types::Json;

use super::thread::{MAX_CHARS, REFUSED_INPUT, THREAD_INPUT, cut, inputs, rendered};
use crate::store::persistence::wright::{AcceptedFinding, CauseThread, OpenQuestion, OwnFollowup};

fn question(id: i64) -> OpenQuestion {
    let start = format!("question {id} \"why\" ");
    let fill = "\\\"".repeat((400 - start.len()) / 2);
    OpenQuestion {
        id,
        question: format!("{start}{fill}"),
        created_at: Utc::now(),
    }
}

fn long(words: &str) -> String {
    format!("{words} {}", "\n\"x\"".repeat(4 * 1024))
}

fn finding(id: i64) -> AcceptedFinding {
    AcceptedFinding {
        id,
        created_at: Utc::now(),
        problem_id: 3,
        symptom: long("symptom"),
        suspected_cause: long("suspected"),
        confirmed_cause: Some(long("confirmed")),
        cause_established: true,
        owning_part: Some("crates/mike-wright/src/wright/mod.rs".to_owned()),
        kind: "code_defect".to_owned(),
        remedy: long("remedy"),
        evidence: Value::Array(
            (0..100)
                .map(|n| json!({"kind": "file", "ref": format!("{n}{}", "r".repeat(1000))}))
                .collect(),
        ),
    }
}

fn many(of: impl Fn(i64) -> Value, count: i64) -> Json<Vec<Value>> {
    Json((0..count).map(of).collect())
}

fn after_forty_findings() -> CauseThread {
    let text = "t".repeat(300);
    CauseThread {
        last: Some(Json(finding(40))),
        earlier: many(|n| json!({"id": 39 - n, "cause": text}), 20),
        earlier_total: 39,
        questions: Json((1..=200).map(question).collect()),
        ruled_out: many(|_| json!("r".repeat(200)), 40),
        repairs: many(|n| json!({"id": n, "reason": text}), 20),
        followups: Json(
            (1..=20)
                .map(|id| OwnFollowup {
                    id,
                    kind: "hardening".to_owned(),
                    state: "open".to_owned(),
                    issue_number: None,
                    title: Some("t".repeat(200)),
                    body: Some(long("body")),
                })
                .collect(),
        ),
        news: many(|n| json!({"id": n, "summary": text}), 40),
        attempts: many(|n| json!({"run": n, "why": text}), 10),
        ..CauseThread::empty(5)
    }
}

fn ids(list: &Value) -> Vec<i64> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["id"].as_i64())
        .collect()
}

#[test]
fn after_forty_findings_every_file_fits_and_no_question_is_lost() {
    let thread = after_forty_findings();
    let files = inputs(&thread);
    for (name, value) in &files {
        assert!(
            rendered(value) <= MAX_CHARS,
            "{name} is {} characters",
            rendered(value)
        );
    }
    let (name, record) = &files[0];
    assert_eq!(name, THREAD_INPUT);
    let first = &record["open_questions"][0];
    assert_eq!(first["id"], 1);
    assert_eq!(first["question"], question(1).question);
    assert_eq!(record["more_open_questions"]["count"], 190);
    assert_eq!(record["last_finding"]["finding_id"], 40);

    let mut seen = ids(&record["open_questions"]);
    for (n, (name, file)) in files[1..].iter().enumerate() {
        assert_eq!(*name, format!("open_questions_{}.json", n + 1));
        for item in file.as_array().into_iter().flatten() {
            let id = item["id"].as_i64().unwrap_or_default();
            assert_eq!(item["question"], question(id).question);
        }
        seen.extend(ids(file));
    }
    assert_eq!(seen, (1..=200).collect::<Vec<i64>>());
}

#[test]
fn what_does_not_fit_is_counted_and_the_newest_is_kept() {
    let thread = CauseThread {
        questions: Json(vec![question(1)]),
        ..after_forty_findings()
    };
    let record = &inputs(&thread)[0].1;
    for (part, total) in [("news", 40), ("repairs", 20), ("earlier_findings", 39)] {
        let kept = record[part].as_array().map_or(0, Vec::len);
        assert!(kept > 0, "{part} is empty");
        assert_eq!(record["left_out"][part], total - kept, "{part}");
    }
    assert_eq!(record["news"][0]["id"], 0);
}

#[test]
fn a_cause_with_no_finding_has_a_short_record_and_one_file() {
    let files = inputs(&CauseThread::empty(5));
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].1["last_finding"], Value::Null);
    assert_eq!(files[0].1["open_questions"], json!([]));
    assert!(files[0].1.get("left_out").is_none());
}

#[test]
fn a_refused_output_is_its_own_file_and_is_called_not_accepted() {
    let thread = CauseThread {
        refused: Some(Json(
            serde_json::from_value(json!({"run": 8, "why": "kind is `guess`", "output": "{}"}))
                .unwrap_or_else(|e| panic!("{e}")),
        )),
        ..CauseThread::empty(5)
    };
    let files = inputs(&thread);
    assert_eq!(files[1].0, REFUSED_INPUT);
    assert_eq!(files[1].1["why"], "kind is `guess`");
    assert!(
        files[1].1["about"]
            .as_str()
            .is_some_and(|about| about.contains("did not accept"))
    );
}

#[test]
fn cut_text_says_how_much_was_left_out() {
    assert_eq!(cut("short", 10), "short");
    let text = cut(&"a".repeat(500), 100);
    assert!(text.chars().count() <= 100, "{text}");
    assert!(text.ends_with("[... 440 characters left out]"), "{text}");
}
