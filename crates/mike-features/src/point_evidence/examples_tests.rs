use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::examples::{
    BLIND_REVIEW, COMMITTED, DECLARED_TEST, FOLLOWED_UP, of_blind_check, of_probe, of_restated,
    of_review,
};
use super::phrases::of_excuse;
use super::rows::{BlindRow, ExcuseRow, ProbeRow, RestatedRow, ReviewedRow};
use crate::dossier::directive_point::state::units;
use crate::llm::decisions::learning::{NewExample, origin_read, origin_there};
use crate::store::persistence::dossier_entries::DirectiveSourceRow;

fn made_of(example: &NewExample) -> Value {
    example.ask.clone().unwrap_or_default()["origins"].take()
}

fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::minutes(minutes)
}

fn probe() -> ProbeRow {
    ProbeRow {
        session_id: 5,
        project_path: "/work/app".to_owned(),
        first_turn_id: 51,
        first_prompt: Some("continue".to_owned()),
        decided_at: at(10),
        operator_prompts: 1,
        turns: 1,
        group_key: "session:5".to_owned(),
        ..ProbeRow::default()
    }
}

#[test]
fn of_probe_later_work_shows_a_real_session_once_per_event() {
    let row = ProbeRow {
        commit_event_id: Some(7),
        commit_at: Some(at(40)),
        third_prompt_turn_id: Some(9),
        third_prompt_at: Some(at(30)),
        ..probe()
    };
    let found = of_probe(&row);
    let sources: Vec<&str> = found.iter().map(|e| e.source.as_str()).collect();
    assert_eq!(sources, vec![COMMITTED.name, FOLLOWED_UP.name]);
    for example in &found {
        assert_eq!(example.target, "false");
        assert_eq!(example.axis, "session_*");
        assert_eq!(example.item_key, "session:5");
        assert!(example.available_at > example.decided_at);
        assert_eq!(example.features["operator_prompts"], json!(2.0_f64.ln()));
        assert!(example.incumbent.is_none());
        assert_eq!(
            made_of(example),
            json!([
                origin_there("session", 5),
                origin_read("turn", 51, "continue")
            ])
        );
    }
}

#[test]
fn of_probe_without_a_later_event_is_no_example() {
    assert!(of_probe(&probe()).is_empty());
}

#[test]
fn of_probe_a_case_the_facts_had_settled_is_left_out() {
    let row = ProbeRow {
        commits: 1,
        commit_event_id: Some(7),
        commit_at: Some(at(40)),
        ..probe()
    };
    assert!(of_probe(&row).is_empty());
}

#[test]
fn of_probe_a_declared_test_is_one_group_per_job_and_hides_its_name() {
    let row = ProbeRow {
        declared: Some("let-through-check".to_owned()),
        launcher: Some("mike_job".to_owned()),
        ..probe()
    };
    let found = of_probe(&row);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].source, DECLARED_TEST.name);
    assert_eq!(found[0].target, "true");
    assert_eq!(found[0].group_key, "task:let-through-check");
    let asked = found[0].ask.clone().unwrap_or_default().to_string();
    assert!(!asked.contains("let-through-check"));
    assert!(!asked.contains("mike_job"), "{asked}");
    assert_eq!(found[0].features["launched_by_a_program"], 0.0);
    assert_eq!(found[0].features["launcher_unknown"], 1.0);
    assert_eq!(
        (found[0].source_version, FOLLOWED_UP.version),
        (2, 1),
        "rows kept with the launcher in sight belong to version 1"
    );
}

fn said(turn_id: i64, request: i64, text: &str) -> DirectiveSourceRow {
    DirectiveSourceRow {
        turn_id,
        session_id: 3,
        start_request_id: request,
        user_prompt: text.to_owned(),
        created_at: at(turn_id),
    }
}

#[test]
fn of_restated_labels_the_earlier_instruction_and_not_the_restatement() {
    let units = units(&[
        said(1, 100, "Then push when green."),
        said(8, 800, "I told you not to push. Please push nothing."),
    ]);
    let row = RestatedRow {
        turn_id: 8,
        session_id: 3,
        created_at: at(8),
        user_prompt: "I told you not to push.".to_owned(),
        group_key: "session:3".to_owned(),
    };
    let found = of_restated(&row, &units);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].target, "forbids");
    assert!(found[0].item_key.starts_with("request:100/push/"));
    assert_eq!((found[0].decided_at, found[0].available_at), (at(1), at(8)));
    assert_eq!(
        made_of(&found[0]),
        json!([
            origin_read("turn", 1, "Then push when green."),
            origin_read("turn", 8, "I told you not to push."),
        ])
    );
}

fn excuse(user_prompt: &str, findings: i64) -> ExcuseRow {
    let reply = "I left it. The failure is pre-existing.";
    let start = reply.find("pre-existing").unwrap_or_default();
    ExcuseRow {
        next_turn_id: 4,
        said_at: at(4),
        user_prompt: user_prompt.to_owned(),
        session_id: 3,
        reply_turn_id: 2,
        request_id: 77,
        category: "deflecting_blame".to_owned(),
        matched_text: "pre-existing".to_owned(),
        match_start: i32::try_from(start).unwrap_or_default(),
        match_end: i32::try_from(start + 12).unwrap_or_default(),
        completed_at: Some(at(3)),
        findings,
        reply: Some(reply.to_owned()),
        group_key: "session:3".to_owned(),
    }
}

#[test]
fn of_restated_leaves_open_which_of_two_earlier_instructions_was_meant() {
    let units = units(&[
        said(1, 100, "Then push when green."),
        said(5, 500, "Do not push the docs."),
        said(8, 800, "I told you not to push."),
    ]);
    let row = RestatedRow {
        turn_id: 8,
        session_id: 3,
        created_at: at(8),
        user_prompt: "I told you not to push.".to_owned(),
        group_key: "session:3".to_owned(),
    };
    assert!(of_restated(&row, &units).is_empty());
}

#[test]
fn of_excuse_needs_one_finding_and_words_about_the_reply() {
    let found = of_excuse(&excuse("that is an excuse again", 1));
    assert_eq!(
        found.map(|e| (made_of(&e), e.target)),
        Some((
            json!([
                origin_there("request", 77),
                origin_there("turn", 2),
                origin_read("turn", 4, "that is an excuse again"),
            ]),
            "true".to_owned()
        ))
    );
    assert!(of_excuse(&excuse("that is an excuse again", 2)).is_none());
    assert!(of_excuse(&excuse("fix it, no excuses", 1)).is_none());
}

fn reviewed(next_prompt: &str) -> ReviewedRow {
    ReviewedRow {
        label_id: 6,
        turn_id: 12,
        session_id: 3,
        label: "corrected".to_owned(),
        set_at: at(90),
        user_prompt: "fix it".to_owned(),
        closing_reply: Some("fixed".to_owned()),
        next_prompt: next_prompt.to_owned(),
        decided_at: at(12),
        group_key: "session:3".to_owned(),
        origins: sqlx::types::Json(Vec::new()),
    }
}

#[test]
fn of_review_leaves_a_turn_nobody_answered_out() {
    let source = |row| of_review(&row).map(|e| e.source);
    assert_eq!(
        source(reviewed("still broken")).as_deref(),
        Some(BLIND_REVIEW.name)
    );
    assert_eq!(source(reviewed("  ")), None);
}

#[test]
fn of_blind_check_leaves_an_unsure_answer_and_an_item_without_numbers_out() {
    let row = |answer: &str, features| BlindRow {
        check_id: 1,
        source: "blind_check".to_owned(),
        point: "directive".to_owned(),
        variant: "directive_v3".to_owned(),
        axis: "unit_*".to_owned(),
        question_key: "unit_2".to_owned(),
        item_key: "request:1/push/0".to_owned(),
        group_key: "session:3".to_owned(),
        session_id: Some(3),
        decided_at: at(1),
        answered_at: at(50),
        answer: answer.to_owned(),
        incumbent: Some("neither".to_owned()),
        features,
    };
    let numbers = json!({ "unit_2": { "negated": 1.0 } });
    let found = of_blind_check(&row("forbids", numbers.clone()));
    assert_eq!(
        found.map(|e| (e.target, e.features)),
        Some(("forbids".to_owned(), json!({ "negated": 1.0 })))
    );
    assert!(of_blind_check(&row("unsure", numbers)).is_none());
    assert!(of_blind_check(&row("forbids", json!({}))).is_none());
}
