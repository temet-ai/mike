use chrono::Duration;
use serde_json::json;

use super::*;

const POINT: &str = "mail_reply_link";
const VARIANT: &str = "mail_reply_link_v1";

fn chosen(model: i64, kind: &str) -> Selected {
    Selected {
        point: POINT.to_owned(),
        variant: VARIANT.to_owned(),
        axis: "which".to_owned(),
        model,
        digest: None,
        since: DateTime::UNIX_EPOCH,
        reason: "better on newer cases".to_owned(),
        kind: kind.to_owned(),
    }
}

fn load(machine: &str, status: &str, model: Option<i64>) -> Load {
    Load {
        point: POINT.to_owned(),
        machine: machine.to_owned(),
        variant: VARIANT.to_owned(),
        axis: "which".to_owned(),
        artifact_id: model,
        digest: None,
        status: status.to_owned(),
        error: (status == "corrupt").then(|| "the digest does not match".to_owned()),
        at: DateTime::UNIX_EPOCH,
    }
}

fn served(machine: &str, model: i64, times: i64, hour: i64) -> Served {
    Served {
        point: POINT.to_owned(),
        variant: VARIANT.to_owned(),
        axis: "which".to_owned(),
        machine: machine.to_owned(),
        model: Some(model),
        served: times,
        served_lately: times,
        last_at: DateTime::UNIX_EPOCH + Duration::hours(hour),
    }
}

fn fit(key: &str, counts: Value, metrics: Value, policy: Value) -> Fit {
    Fit {
        key: key.to_owned(),
        id: 1,
        variant: VARIANT.to_owned(),
        axis: "which".to_owned(),
        at: DateTime::UNIX_EPOCH,
        manifest: "0".repeat(64),
        decision: "kept".to_owned(),
        reason: "a test".to_owned(),
        windows: Value::Null,
        counts,
        metrics,
        policy,
        artifact_id: None,
        compared_with: None,
        code_version: None,
        train: None,
        calibration: None,
        test: None,
        reserved: None,
        unusable: None,
    }
}

fn counted(rows: &[Requirement]) -> Vec<(&str, Option<i64>, Option<i64>)> {
    rows.iter().map(|r| (r.phase, r.have, r.want)).collect()
}

#[test]
fn chosen_loaded_and_answering_are_three_different_counts() {
    let uses = InUse {
        selected: vec![chosen(9, "shared")],
        loads: vec![
            load("desk", "loaded", Some(9)),
            load("laptop", "loaded", Some(4)),
            load("server", "corrupt", Some(9)),
        ],
        served: vec![served("laptop", 4, 12, 1)],
    };
    let now = standing(POINT, &uses, true);
    assert_eq!((now.selected, now.loaded_on), (1, Some(1)));
    assert_eq!((now.served, now.active), (12, 0));

    let answering = InUse {
        served: vec![served("laptop", 4, 12, 1), served("desk", 9, 3, 2)],
        ..uses
    };
    assert_eq!(standing(POINT, &answering, true).active, 1);
    assert_eq!(standing(POINT, &answering, false).active, 0);
    assert_eq!(
        standing("turn_judge", &answering, true),
        Standing::default()
    );
}

#[test]
fn a_lesson_model_reports_no_loads_so_none_are_claimed() {
    let uses = InUse {
        selected: vec![chosen(3, "lessons")],
        ..InUse::default()
    };
    assert_eq!(standing(POINT, &uses, true).loaded_on, None);
}

#[test]
fn each_machine_shows_what_it_loaded_and_what_it_last_answered_with() {
    let uses = InUse {
        selected: vec![chosen(9, "shared")],
        loads: vec![load("desk", "loaded", Some(9))],
        served: vec![
            served("desk", 4, 5, 1),
            served("desk", 9, 2, 8),
            served("laptop", 4, 7, 3),
        ],
    };
    let shown = shown(uses, true, None);
    let rows: Vec<_> = shown
        .machines
        .iter()
        .map(|m| (m.machine.as_str(), m.loaded_model, m.served_model, m.served))
        .collect();
    assert_eq!(
        rows,
        vec![("desk", Some(9), Some(9), 7), ("laptop", None, Some(4), 7)]
    );
}

#[test]
fn a_fit_is_measured_by_the_policy_it_was_judged_by() {
    let counts = json!({
        "train": {"cases": 90, "by_answer": {"true": 70, "false": 20}},
        "calibration": {"cases": 18}, "test": {"groups": 12}
    });
    let judged = fit(
        "run:1",
        counts,
        Value::Null,
        json!({"min_class_examples": 40, "min_test_groups": 25}),
    );
    assert_eq!(
        counted(&requirements_of(&judged, &[])),
        vec![
            ("train", Some(20), Some(40)),
            ("calibration", Some(18), Some(40)),
            ("test", Some(12), Some(25)),
        ]
    );
    let among_options = Terms {
        variant: VARIANT.to_owned(),
        axis: "which".to_owned(),
        ranked: true,
        groups: None,
        per_answer: None,
        has_run: true,
    };
    let ranked = requirements_of(&judged, &[among_options]);
    assert_eq!((ranked[0].have, ranked[0].want), (Some(90), Some(80)));
}

#[test]
fn a_fit_that_kept_no_counts_shows_how_many_cases_it_used() {
    let used = Fit {
        train: Some(300),
        calibration: Some(50),
        ..fit("run:1", json!({}), Value::Null, json!({}))
    };
    let among_options = Terms {
        variant: VARIANT.to_owned(),
        axis: "which".to_owned(),
        ranked: true,
        groups: None,
        per_answer: None,
        has_run: true,
    };
    let rows = requirements_of(&used, &[among_options]);
    let have: Vec<Option<i64>> = rows.iter().map(|row| row.have).collect();
    assert_eq!(have, vec![Some(300), Some(50), None]);
}

#[test]
fn lesson_fits_show_their_own_thresholds_per_phase_and_the_proof() {
    let thin = json!({
        "train": {"applied": 31, "beside": 12, "families": 20},
        "of_each_wanted": 50, "families_wanted": 50
    });
    let rows = requirements_of(&fit("lessons:1", Value::Null, thin, Value::Null), &[]);
    assert_eq!(
        counted(&rows),
        vec![
            ("train", Some(31), Some(50)),
            ("train", Some(12), Some(50)),
            ("train", Some(20), Some(50)),
        ]
    );
    let hold = json!({"applied_families": 60, "applied_families_wanted": 75, "proof": "too_few_applied_families"});
    let keep = json!({"drawn_families": 4, "drawn_families_wanted": 30, "sent_families": 41, "sent_families_wanted": 30, "proof": "too_few_drawn_families"});
    let whole = json!({
        "train": {"applied": 80, "beside": 90, "families": 70},
        "warm": {"hold": hold, "keep": keep, "chosen_on": {"families": 16, "wanted": 15}}
    });
    let rows = requirements_of(&fit("lessons:2", Value::Null, whole, Value::Null), &[]);
    assert_eq!(
        counted(&rows)[3..],
        [
            ("calibration", Some(16), Some(15)),
            ("test", Some(60), Some(75)),
            ("test", Some(4), Some(30)),
            ("test", Some(41), Some(30)),
        ]
    );
    assert_eq!(rows[4].proof.as_deref(), Some("too_few_applied_families"));
    assert_eq!(rows[0].want, None);
}

#[test]
fn a_question_without_a_run_shows_the_terms_of_its_first_fit() {
    let first = Terms {
        variant: VARIANT.to_owned(),
        axis: "which".to_owned(),
        ranked: false,
        groups: Some(12),
        per_answer: None,
        has_run: false,
    };
    assert_eq!(
        counted(&needs(&[], &[first])),
        vec![
            ("train", None, Some(20)),
            ("calibration", None, Some(20)),
            ("test", None, Some(12)),
        ]
    );
}

#[test]
fn a_question_without_a_case_shows_how_far_it_is_from_a_first_fit() {
    let source = |axis: &str, role: &str| Source {
        axis: axis.to_owned(),
        source: "blind_check".to_owned(),
        version: 1,
        writer: "operator".to_owned(),
        role: role.to_owned(),
        observes: "an event".to_owned(),
        reason: "a test".to_owned(),
    };
    let sources = [
        source("which", "fit"),
        source("which", "fit"),
        source("other", "review"),
    ];
    let rows = needs_without_a_case(&sources);
    let shown: Vec<_> = rows
        .iter()
        .map(|r| (r.axis.as_str(), r.phase, r.have))
        .collect();
    assert_eq!(
        shown,
        vec![
            ("which", "train", Some(0)),
            ("which", "calibration", Some(0)),
            ("which", "test", Some(0)),
        ]
    );
    assert!(rows.iter().all(|r| r.want.is_some_and(|want| want > 0)));
    assert!(needs_without_a_case(&sources[2..]).is_empty());
}
