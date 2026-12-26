use serde_json::{Value, json};
use uuid::Uuid;

use super::{Outcome, answer};
use crate::api::fleet::report::Route;
use crate::launch::fleet::leaves::check_output::NoOutput;
use crate::launch::fleet::report::{CHECK_NOT_YET, CommitFacts, Exercised, ReportRequest};
use crate::launch::fleet::report_proof::ReportProof;
use crate::launch::fleet::ruling_proof::RulingProof;

fn ruling(outcome: &str, required: bool, problem: Option<&str>) -> RulingProof {
    RulingProof {
        note: Uuid::from_u128(7),
        obligation_id: "Q29".into(),
        task: "T6".into(),
        required,
        version: Some(1),
        command: Some("cargo test".into()),
        expected_exit_code: Some(0),
        commit: None,
        state: None,
        ledger: None,
        check_id: Some(3),
        started_at: None,
        finished_at: None,
        outcome: outcome.into(),
        problem: problem.map(str::to_string),
        output: Some("the whole output of the ruling".into()),
    }
}

fn facts(proof: ReportProof) -> CommitFacts {
    CommitFacts {
        commit: Some("a".repeat(40)),
        check: CHECK_NOT_YET.into(),
        checked_after_last_change: None,
        brief_version: Some(1),
        check_command: "make check".into(),
        proof,
    }
}

fn told(
    (route, declared_floor, told_acceptance): (Route, bool, bool),
    unestablished: &[String],
    proof: ReportProof,
) -> anyhow::Result<Value> {
    let req = ReportRequest {
        task: "T6".into(),
        slice: "the answer".into(),
        unestablished: Some(unestablished.to_vec()),
        ..ReportRequest::default()
    };
    let outcome = Outcome {
        note: Uuid::from_u128(9),
        route,
        declared_floor,
        told_acceptance,
        no_output: None,
    };
    let shown = answer(
        Uuid::from_u128(8),
        &req,
        vec!["C6".into()],
        facts(proof),
        &outcome,
    );
    Ok(serde_json::to_value(shown)?)
}

#[test]
fn the_status_says_who_reads_the_report_next() -> anyhow::Result<()> {
    for (route, words) in [
        ((Route::Judge, false, false), "waiting for the judge"),
        (
            (Route::Judge, true, false),
            "waiting for the task's floor, then the judge",
        ),
        (
            (Route::Acceptance, false, true),
            "sent to the acceptance seat",
        ),
        (
            (Route::Acceptance, false, false),
            "recorded; the acceptance seat could not be mailed",
        ),
        (
            (Route::Recorded, false, false),
            "recorded; without a commit no judge reads it",
        ),
    ] {
        let shown = told(route, &[], ReportProof::default())?;
        assert_eq!(shown["status"], words);
        assert_eq!(shown["refused"], json!([]), "{shown}");
        assert_eq!(shown["shortened"], false, "{shown}");
    }
    Ok(())
}

#[test]
fn a_missing_commit_and_each_required_ruling_without_a_pass_are_refused() -> anyhow::Result<()> {
    let proof = ReportProof {
        rulings: vec![
            ruling("passed", true, None),
            ruling("missing", false, None),
            ruling("failed", true, None),
            ruling(
                "unverifiable",
                true,
                Some("the receipt names another commit"),
            ),
        ],
        rulings_unavailable: Some("the database is away".into()),
        ..ReportProof::default()
    };
    let shown = told((Route::NoCommit, true, false), &[], proof)?;
    let note = Uuid::from_u128(7);
    assert_eq!(
        shown["refused"],
        json!([
            "no commit: commit with fleet_commit and report again",
            "the task's rulings could not be read: the database is away",
            format!("ruling Q29 (note {note}) is failed"),
            format!("ruling Q29 (note {note}) is unverifiable: the receipt names another commit"),
        ])
    );
    assert_eq!(shown["refused_total"], 4);
    Ok(())
}

#[test]
fn long_entries_are_counted_and_marked_as_shortened() -> anyhow::Result<()> {
    let route = (Route::Judge, false, false);
    let short = told(
        route,
        &["one  thing\nleft".to_string()],
        ReportProof::default(),
    )?;
    assert_eq!(short["unestablished"], json!(["one thing left"]));
    assert_eq!(short["shortened"], false);

    let many: Vec<String> = (0..40)
        .map(|n| format!("{n} é{}", " word".repeat(500)))
        .collect();
    let proof = ReportProof {
        rulings: vec![ruling("failed", true, Some(&"why ".repeat(900))); 30],
        ..ReportProof::default()
    };
    let shown = told(route, &many, proof)?;
    assert_eq!(shown["unestablished_total"], 40);
    assert_eq!(shown["refused_total"], 30);
    assert_eq!(shown["shortened"], true);
    let text = serde_json::to_string_pretty(&json!({"report": shown}))?;
    let size = text.chars().count();
    assert!(size < 4_000, "{size} characters: {text}");
    Ok(())
}

#[test]
fn a_long_command_without_output_is_named_by_its_start() -> anyhow::Result<()> {
    let req = ReportRequest {
        exercised: Some(Exercised {
            command: format!("make start{}", " word".repeat(500)),
            exit: Some(0),
            output_ref: "above".into(),
        }),
        ..ReportRequest::default()
    };
    let outcome = Outcome {
        note: Uuid::from_u128(9),
        route: Route::Judge,
        declared_floor: false,
        told_acceptance: false,
        no_output: Some(NoOutput::PrintedNothing),
    };
    let shown = answer(
        Uuid::from_u128(8),
        &req,
        Vec::new(),
        facts(ReportProof::default()),
        &outcome,
    );
    let shown = serde_json::to_value(shown)?;
    let warning = shown["warnings"][0].as_str().unwrap_or_default();
    assert!(warning.contains("`make start word"), "{warning}");
    assert!(
        warning.contains("its newest run printed nothing"),
        "{warning}"
    );
    assert!(warning.chars().count() < 600, "{warning}");
    assert_eq!(shown["shortened"], true, "{shown}");
    assert_eq!(shown["refused"], json!([]), "{shown}");
    Ok(())
}
