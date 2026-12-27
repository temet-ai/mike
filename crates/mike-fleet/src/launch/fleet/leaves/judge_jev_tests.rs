use std::collections::BTreeMap;

use serde_json::json;

use super::*;
use crate::launch::fleet::decisions::test_support::{jev_decider, noul_body, shared_db, stub_jev};
use crate::launch::fleet::floor::{FailCode, Outcome};
use crate::launch::fleet::leaves::ReportFacts;
use crate::llm::decisions::Answer;
use crate::llm::decisions::record::DecisionMode;

fn criterion(id: &str) -> CriterionText {
    CriterionText {
        id: id.to_owned(),
        text: format!("{id} holds"),
        check: "The tests of the parser pass.".to_owned(),
    }
}

pub(super) fn input(exit: Option<i32>, unestablished: &[&str]) -> JudgeInput {
    JudgeInput {
        task: "T1".to_owned(),
        criteria: vec![criterion("C1"), criterion("C2")],
        report: ReportFacts {
            commit: "abc123".to_owned(),
            criteria: vec!["C1".to_owned(), "C2".to_owned()],
            exercised_command: "make test".to_owned(),
            exercised_exit: exit,
            exercised_output_ref: "receipt 3".to_owned(),
            exercised_output: String::new(),
            check_tests: Vec::new(),
            cited_receipts: Vec::new(),
            tests_changed: vec!["a_test.rs".to_owned()],
            unestablished: unestablished.iter().map(|s| (*s).to_owned()).collect(),
        },
        floor: Outcome::Passed {
            sha: "abc123".to_owned(),
        },
        diffs: vec!["+fn a() {}".to_owned()],
        open_obligations: Vec::new(),
        task_brief: String::new(),
        shared_with: Vec::new(),
        earlier_verdicts: Vec::new(),
        proofs: Vec::new(),
        exercised: None,
    }
}

fn of_note() -> DecisionSubject {
    DecisionSubject {
        message_uuid: Some(uuid::Uuid::new_v4()),
        ..DecisionSubject::default()
    }
}

pub(super) fn answers(c1: f64, c2: f64) -> Asked {
    let noul = |p: f64| Answer::Noul {
        noul: p,
        confidence: None,
    };
    Asked::answered(BTreeMap::from([
        ("criterion_1".to_owned(), noul(c1)),
        ("criterion_2".to_owned(), noul(c2)),
    ]))
}

#[test]
fn compose_every_criterion_shown_met_passes() {
    assert_eq!(
        compose(&answers(0.9, 0.8), &input(Some(0), &[])),
        Composed::Pass { weakest: 0.8 }
    );
}

#[test]
fn compose_one_criterion_not_shown_fails_with_that_criterion() {
    let Composed::Fail { unmet } = compose(&answers(0.9, 0.1), &input(Some(0), &[])) else {
        panic!("a failure is composed");
    };
    assert_eq!(unmet, vec![("C2".to_owned(), 0.1)]);
}

#[test]
fn compose_a_middling_answer_asks_for_a_check() {
    assert_eq!(
        compose(&answers(0.9, 0.5), &input(Some(0), &[])),
        Composed::Check
    );
}

#[test]
fn compose_a_pass_with_unestablished_claims_or_a_red_exercise_asks_for_a_check() {
    assert_eq!(
        compose(&answers(0.9, 0.9), &input(Some(0), &["the live deploy"])),
        Composed::Check
    );
    assert_eq!(
        compose(&answers(0.9, 0.9), &input(Some(1), &[])),
        Composed::Check
    );
}

fn with(met: (f64, f64), extra: &[(&str, f64)]) -> Asked {
    let mut answers = BTreeMap::new();
    let all = [("criterion_1", met.0), ("criterion_2", met.1)];
    for (key, p) in all.iter().chain(extra) {
        answers.insert(
            (*key).to_owned(),
            Answer::Noul {
                noul: *p,
                confidence: None,
            },
        );
    }
    Asked::answered(answers)
}

#[test]
fn compose_a_lean_met_by_the_criterions_own_green_check_passes() {
    let asked = with((0.9, 0.6), &[("runs_check_1", 0.9), ("runs_check_2", 0.9)]);
    assert_eq!(
        compose(&asked, &input(Some(0), &[])),
        Composed::Pass { weakest: 0.6 }
    );
}

#[test]
fn compose_a_lean_met_by_another_command_asks_for_a_check() {
    let asked = with((0.9, 0.6), &[("runs_check_1", 0.9), ("runs_check_2", 0.2)]);
    assert_eq!(compose(&asked, &input(Some(0), &[])), Composed::Check);
}

#[test]
fn compose_a_caveat_no_criterion_needs_still_passes() {
    let asked = with((0.9, 0.9), &[("caveat_1", 0.1), ("caveat_2", 0.2)]);
    assert_eq!(
        compose(&asked, &input(Some(0), &["an estimate the check allows"])),
        Composed::Pass { weakest: 0.9 }
    );
}

#[test]
fn compose_a_caveat_a_criterion_needs_asks_for_a_check() {
    let asked = with((0.9, 0.9), &[("caveat_1", 0.1), ("caveat_2", 0.8)]);
    assert_eq!(
        compose(&asked, &input(Some(0), &["C2 not seen live"])),
        Composed::Check
    );
}

#[test]
fn questions_ask_about_caveats_only_when_the_report_lists_some() {
    let plain = questions(&[criterion("C1")], &input(Some(0), &[]).report);
    assert!(plain.contains_key("runs_check_1"));
    assert!(!plain.contains_key("caveat_1"));
    let caveated = questions(&[criterion("C1")], &input(Some(0), &["x"]).report);
    assert!(caveated.contains_key("caveat_1"));
}

#[test]
fn compose_a_failed_call_asks_for_a_check() {
    assert_eq!(
        compose(&Asked::failed_with("timeout"), &input(Some(0), &[])),
        Composed::Check
    );
}

#[test]
fn answer_of_a_failure_names_what_is_needed_so_the_judge_validation_accepts_it() {
    let input = input(Some(0), &[]);
    let composed = Composed::Fail {
        unmet: vec![("C2".to_owned(), 0.1)],
    };
    let Some(answer) = answer_of(&composed, &input) else {
        panic!("an answer is composed");
    };
    assert_eq!(answer.verdict, JudgeVerdict::Fail);
    assert_eq!(answer.criteria, vec!["C2".to_owned()]);
    assert_eq!(answer.sha, "abc123");
    assert!(answer.needed.is_some_and(|n| n.contains("C2")));
    assert!(!answer.evidence_read.is_empty());
}

#[test]
fn answer_of_a_check_composes_nothing() {
    assert_eq!(answer_of(&Composed::Check, &input(Some(0), &[])), None);
}

#[test]
fn state_cuts_a_long_diff_between_its_head_and_its_tail() {
    let mut long = input(Some(0), &[]);
    long.diffs = vec![format!("{}{}", "a".repeat(5000), "z".repeat(5000))];
    let state = state(&long);
    let diff = state["diff"].as_str().unwrap_or_default();
    assert!(diff.starts_with('a') && diff.ends_with('z'));
    assert!(diff.contains("diff cut here"));
}

#[test]
fn state_carries_the_task_brief_and_the_tasks_that_share_its_criteria() {
    let mut shared = input(Some(0), &[]);
    shared.task_brief = "C1: the shared types only".to_owned();
    shared.shared_with = vec![super::super::judge::SharedTask {
        task: "T3".to_owned(),
        name: "CLI".to_owned(),
        criteria: vec!["C1".to_owned()],
    }];
    let state = state(&shared);
    assert_eq!(state["task_brief"], "C1: the shared types only");
    assert_eq!(state["shared_with"][0]["task"], "T3");
}

#[test]
fn state_never_shows_jev_its_own_earlier_answers_the_round_or_the_floor_sha() {
    let mut third = input(Some(0), &[]);
    third.earlier_verdicts = vec![super::super::judge::EarlierVerdict {
        round: 1,
        passed: false,
        criteria: vec!["C1".to_owned()],
        needed: "show C1".to_owned(),
    }];
    let state = state(&third);
    for field in ["earlier_verdicts", "round", "floor_passed_at"] {
        assert!(state.get(field).is_none(), "{field}");
    }
    assert_eq!(state["task"], "T1");
}

#[test]
fn the_question_asks_for_this_tasks_part_of_a_criterion() {
    let asked = questions(&[criterion("C1")], &input(Some(0), &[]).report);
    let text = serde_json::to_string(&asked["criterion_1"]).unwrap_or_default();
    assert!(text.contains("this task's part of criterion C1"), "{text}");
}

#[tokio::test]
async fn jev_judge_on_answers_that_show_every_criterion_passes() -> anyhow::Result<()> {
    let Some(handle) = shared_db().await? else {
        return Ok(());
    };
    let server = stub_jev(
        200,
        noul_body(&[
            ("criterion_1", 0.9),
            ("criterion_2", 0.85),
            ("runs_check_1", 0.9),
            ("runs_check_2", 0.9),
        ]),
    )
    .await;
    let decider = jev_decider(&server, &handle, POINT, DecisionMode::On);
    let judged = jev_judge(&decider, &input(Some(0), &[]), of_note()).await;
    assert_eq!(judged.map(|j| j.answer.verdict), Some(JudgeVerdict::Pass));
    Ok(())
}

#[tokio::test]
async fn jev_judge_with_a_failing_client_leaves_the_judgement_to_the_model() -> anyhow::Result<()> {
    let Some(handle) = shared_db().await? else {
        return Ok(());
    };
    let server = stub_jev(500, json!({})).await;
    let decider = jev_decider(&server, &handle, POINT, DecisionMode::On);
    let asked = jev_judge(&decider, &input(Some(0), &[]), of_note()).await;
    assert_eq!(asked, None);
    Ok(())
}

#[tokio::test]
async fn jev_judge_below_the_floor_asks_nothing() -> anyhow::Result<()> {
    let Some(handle) = shared_db().await? else {
        return Ok(());
    };
    let server = stub_jev(
        200,
        noul_body(&[("criterion_1", 0.9), ("criterion_2", 0.9)]),
    )
    .await;
    let decider = jev_decider(&server, &handle, POINT, DecisionMode::On);
    let mut failed = input(Some(0), &[]);
    failed.floor = Outcome::Failed {
        sha: "abc123".to_owned(),
        code: FailCode::Check,
        line: "make test failed".to_owned(),
    };
    assert_eq!(jev_judge(&decider, &failed, of_note()).await, None);
    assert!(
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty()
    );
    Ok(())
}

fn receipt_row(
    id: i64,
    command: &str,
    exit: i32,
    output: &str,
) -> crate::store::persistence::fleet::TreeCheckRow {
    crate::store::persistence::fleet::TreeCheckRow {
        id,
        run_id: "run".to_owned(),
        state: "s".to_owned(),
        state_after: None,
        command: command.to_owned(),
        started_at: chrono::Utc::now(),
        finished_at: Some(chrono::Utc::now()),
        exit_code: Some(exit),
        output: output.to_owned(),
        askers: Vec::new(),
        told: Vec::new(),
    }
}

#[test]
fn state_carries_the_cited_receipt_command_exit_and_output_tail() {
    use crate::launch::fleet::leaves::check_output::{cited_receipt, cited_receipt_ids};
    assert_eq!(
        cited_receipt_ids("receipt 2556 and Receipt #2557, receipt 2556"),
        vec![2556, 2557]
    );
    let mut judged = input(Some(0), &[]);
    judged.report.cited_receipts = vec![cited_receipt(&receipt_row(
        2556,
        "kit test docker",
        0,
        "scores: docker 0.92\n",
    ))];
    let state = state(&judged);
    let cited = &state["report"]["cited_receipts"][0];
    assert_eq!(cited["receipt"], 2556);
    assert_eq!(cited["command"], "kit test docker");
    assert_eq!(cited["exit_code"], 0);
    assert_eq!(cited["output_tail"], "scores: docker 0.92");
}

#[test]
fn met_question_tells_the_judge_to_weigh_a_cited_receipt() {
    let text = format!("{:?}", met_question(&criterion("C1")));
    assert!(text.contains("report.cited_receipts"));
    assert_eq!(QUESTION_SET, "leaf_judge_v7");
}

fn named(id: &str) -> CriterionText {
    CriterionText {
        check: "make test".to_owned(),
        ..criterion(id)
    }
}

fn proof(criterion: &str, standing: Standing) -> proofs::Proof {
    proofs::Proof {
        criterion: criterion.to_owned(),
        command: "make test".to_owned(),
        standing,
        receipt: Some(7),
        exit_code: Some(i32::from(standing == Standing::Failed)),
        finished_at: None,
    }
}

#[test]
fn a_command_that_is_the_named_check_is_settled_without_a_question() {
    let report = input(Some(0), &[]).report;
    let asked = questions(&[named("C1"), criterion("C2")], &report);
    assert!(!asked.contains_key("runs_check_1"));
    assert!(asked.contains_key("runs_check_2"));
    let mut lean = input(Some(0), &[]);
    lean.criteria = vec![named("C1"), named("C2")];
    assert_eq!(
        compose(&answers(0.9, 0.6), &lean),
        Composed::Pass { weakest: 0.6 }
    );
}

#[test]
fn compose_never_passes_over_a_proof_that_is_not_green_on_the_commit() {
    for standing in [Standing::Stale, Standing::NotRun, Standing::Running] {
        let mut unproven = input(Some(0), &[]);
        unproven.proofs = vec![proof("C1", Standing::Passed), proof("C2", standing)];
        assert_eq!(
            compose(&answers(0.9, 0.9), &unproven),
            Composed::Check,
            "{standing:?}"
        );
    }
    let mut claimed = input(Some(0), &[]);
    claimed.exercised = Some(Standing::Failed);
    assert_eq!(compose(&answers(0.9, 0.9), &claimed), Composed::Check);
}

#[test]
fn a_failed_check_of_a_criterion_refutes_the_report_without_a_model() {
    let mut failing = input(Some(0), &[]);
    assert_eq!(refuted(&failing), None);
    failing.proofs = vec![proof("C2", Standing::Failed)];
    let Some(answer) = refuted(&failing) else {
        panic!("a failed check is an answer");
    };
    assert_eq!(answer.verdict, JudgeVerdict::Fail);
    assert_eq!(answer.criteria, ["C2"]);
    assert!(answer.needed.is_some_and(|n| n.contains("receipt 7")));
}

fn eleven_parts() -> CriterionText {
    let parts: Vec<String> = (0..11).map(|n| format!("part {n}")).collect();
    CriterionText {
        text: format!("the page shows (parts: {})", parts.join("; ")),
        ..criterion("C1")
    }
}

fn clause_answers(missing: Option<usize>) -> Asked {
    let noul = |noul| Answer::Noul {
        noul,
        confidence: None,
    };
    let clauses = (0..11).map(|n| {
        let shown = if Some(n) == missing { 0.1 } else { 0.6 };
        (format!("clause_1_{n}"), noul(shown))
    });
    let met = [("criterion_1".to_owned(), noul(0.95))];
    Asked::answered(clauses.chain(met).collect())
}

#[test]
fn a_ninth_part_that_nothing_shows_holds_the_pass_back() {
    let mut long = input(Some(0), &[]);
    long.criteria = vec![eleven_parts()];
    assert!(questions(&long.criteria, &long.report).contains_key("clause_1_10"));
    assert_eq!(
        compose(&clause_answers(None), &long),
        Composed::Pass { weakest: 0.95 }
    );
    assert_eq!(compose(&clause_answers(Some(8)), &long), Composed::Check);
}

#[test]
fn every_question_is_asked_once_across_the_calls() {
    let criteria = vec![eleven_parts(); 5];
    let all = questions(&criteria, &input(Some(0), &["x"]).report);
    let calls = in_calls(all.clone());
    assert!(calls.len() > 1 && calls.iter().all(|c| c.len() <= QUESTIONS_PER_CALL));
    let asked: BTreeMap<String, Question> = calls.into_iter().flatten().collect();
    assert_eq!(asked, all);
}

#[test]
fn an_answer_missing_from_a_later_call_is_no_verdict() {
    let mut long = input(Some(0), &[]);
    long.criteria = vec![eleven_parts()];
    let first = clause_answers(None);
    let failed = whole_or_failed(&[first, Asked::failed_with("timeout")], &long);
    assert_eq!(compose(&failed, &long), Composed::Check);
}
