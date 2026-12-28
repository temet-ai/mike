use std::collections::BTreeMap;

use super::*;
use crate::llm::decisions::Answer;

fn facts(uncommitted: usize, passed_after: bool, running: bool) -> StopFacts {
    StopFacts {
        seat: "worker-T1".into(),
        task: "T1".into(),
        uncommitted: (0..uncommitted).map(|i| format!("src/f{i}.rs")).collect(),
        last_change_at: None,
        check_passed_after_change: passed_after,
        last_check: None,
        open_asks: Vec::new(),
        check_running: running,
        own_check_running: false,
        own_command_running: None,
        own_agent_running: None,
        done_when: None,
        last_commit_sha: None,
        last_commit_at: None,
        last_report_at: None,
        report_filed_awaiting_verdict: false,
        last_report_refusal: None,
        ..StopFacts::default()
    }
}

fn noul(value: f64) -> Answer {
    Answer::Noul {
        noul: value,
        confidence: None,
    }
}

fn answered(claims: f64, waiting: f64, unanswered: f64) -> Asked {
    Asked::answered(BTreeMap::from([
        (CLAIMS_DONE.to_owned(), noul(claims)),
        (WAITING.to_owned(), noul(waiting)),
        (UNANSWERED.to_owned(), noul(unanswered)),
    ]))
}

fn first_stop() -> StopRequest {
    StopRequest::default()
}

fn second_stop() -> StopRequest {
    StopRequest {
        stop_hook_active: true,
        ..StopRequest::default()
    }
}

#[test]
fn code_step_a_check_passed_after_the_change_lets_the_stop_through() {
    let step = code_step(&facts(2, true, false), &first_stop());
    assert!(matches!(step, Step::Settled(Decision::LetThrough, _)));
}

#[test]
fn code_step_unchecked_uncommitted_changes_push_back_without_asking() {
    let step = code_step(&facts(2, false, false), &first_stop());
    assert!(matches!(step, Step::Settled(Decision::PushBack, _)));
}

#[test]
fn code_step_unchecked_changes_while_a_check_runs_let_the_stop_through() {
    let step = code_step(&facts(2, false, true), &first_stop());
    assert!(matches!(step, Step::Settled(Decision::LetThrough, _)));
}

#[test]
fn code_step_unchecked_changes_after_one_push_back_let_the_stop_through() {
    let step = code_step(&facts(2, false, false), &second_stop());
    assert!(matches!(step, Step::Settled(Decision::LetThrough, _)));
}

#[test]
fn code_step_nothing_uncommitted_and_no_passing_check_asks_the_model() {
    assert_eq!(code_step(&facts(0, false, false), &first_stop()), Step::Ask);
}

#[test]
fn compose_a_done_claim_lets_the_stop_through() {
    let (decision, _, _) = compose(&answered(0.9, 0.1, 0.1), (&working(), &first_stop()));
    assert_eq!(decision, Decision::LetThrough);
}

#[test]
fn compose_waiting_lets_the_stop_through() {
    let (decision, _, _) = compose(&answered(0.1, 0.9, 0.1), (&working(), &first_stop()));
    assert_eq!(decision, Decision::LetThrough);
}

#[test]
fn compose_an_unanswered_question_lets_the_stop_through() {
    let (decision, _, _) = compose(&answered(0.1, 0.1, 0.9), (&working(), &first_stop()));
    assert_eq!(decision, Decision::LetThrough);
}

#[test]
fn compose_none_of_the_three_lets_a_seat_that_owes_nothing_through() {
    let (decision, reason, _) = compose(&answered(0.1, 0.1, 0.1), (&working(), &first_stop()));
    assert_eq!(decision, Decision::LetThrough);
    assert_eq!(reason, NOTHING_MISSING);
}

#[test]
fn compose_none_of_the_three_sends_a_missing_report_back_once_and_names_it() {
    let owing = owing(ReportStanding::NeverFiled);
    let unsure = answered(0.1, 0.1, 0.1);
    let (first, reason, _) = compose(&unsure, (&owing, &first_stop()));
    let (second, _, _) = compose(&unsure, (&owing, &second_stop()));
    assert_eq!((first, second), (Decision::PushBack, Decision::LetThrough));
    assert!(
        reason.starts_with("no report for task T1 is filed"),
        "{reason}"
    );
}

#[test]
fn compose_a_seat_that_waits_or_is_blocked_goes_through_with_a_report_missing() {
    let owing = owing(ReportStanding::NeverFiled);
    for said in [answered(0.1, 0.9, 0.1), answered(0.1, 0.1, 0.9)] {
        let (decision, _, _) = compose(&said, (&owing, &first_stop()));
        assert_eq!(decision, Decision::LetThrough);
    }
}

#[test]
fn compose_a_failed_call_lets_a_seat_that_owes_nothing_through() {
    let (decision, reason, _) =
        compose(&Asked::failed_with("timeout"), (&working(), &first_stop()));
    assert_eq!(decision, Decision::LetThrough);
    assert_eq!(reason, NOTHING_MISSING);
}

#[test]
fn compose_a_failed_call_sends_a_missing_report_back_once_and_names_it() {
    let owing = owing(ReportStanding::Failed);
    let (first, reason, _) = compose(&Asked::failed_with("timeout"), (&owing, &first_stop()));
    let (second, _, _) = compose(&Asked::failed_with("timeout"), (&owing, &second_stop()));
    assert_eq!((first, second), (Decision::PushBack, Decision::LetThrough));
    assert!(
        reason.starts_with("the last report for task T1 did not pass"),
        "{reason}"
    );
    assert!(reason.contains("reads quotes"), "{reason}");
}

#[test]
fn questions_leave_out_the_claim_question_without_a_final_message() {
    assert_eq!(questions(false).len(), 2);
    assert_eq!(questions(true).len(), 3);
}

fn reported() -> StopFacts {
    StopFacts {
        report_filed_awaiting_verdict: true,
        ..facts(0, false, false)
    }
}

#[test]
fn code_step_a_filed_report_without_a_verdict_lets_the_stop_through_without_asking() {
    match code_step(&reported(), &first_stop()) {
        Step::Settled(Decision::LetThrough, reason) => assert!(reason.contains("verdict")),
        other => panic!("expected a let-through, got {other:?}"),
    }
}

#[test]
fn code_step_uncommitted_unchecked_changes_still_push_back_with_a_report_filed() {
    let facts = StopFacts {
        report_filed_awaiting_verdict: true,
        ..facts(2, false, false)
    };
    let step = code_step(&facts, &first_stop());
    assert!(matches!(step, Step::Settled(Decision::PushBack, _)));
}

#[test]
fn questions_name_a_reply_to_its_mail_and_a_verdict_on_its_report() {
    let asked = questions(false);
    let waiting = &asked[WAITING];
    let text = serde_json::to_string(waiting).unwrap_or_default();
    assert!(text.contains("a reply to its mail, or a verdict on its report"));
}

#[test]
fn message_for_jev_keeps_a_short_message_whole() {
    assert_eq!(message_for_jev("done"), "done");
}

#[test]
fn message_for_jev_keeps_the_head_and_the_tail_of_a_long_report() {
    let long = format!("HEAD{}MIDDLE{}TAIL", "a".repeat(3000), "b".repeat(3000));
    let sent = message_for_jev(&long);
    assert!(sent.starts_with("HEADaaa"));
    assert!(sent.ends_with("bbbTAIL"));
    assert!(!sent.contains("MIDDLE"));
    assert_eq!(
        sent.len(),
        MESSAGE_HEAD_BYTES + MESSAGE_TAIL_BYTES + CUT.len()
    );
}

fn working() -> StopFacts {
    facts(0, false, false)
}

fn owing(report: ReportStanding) -> StopFacts {
    StopFacts {
        must_report: true,
        report,
        still_needed: Some("show the parser reads quotes".into()),
        ..working()
    }
}

#[test]
fn compose_a_done_claim_without_the_report_the_task_needs_is_sent_back() {
    let done = answered(0.9, 0.1, 0.1);
    let (never, reason, _) = compose(&done, (&owing(ReportStanding::NeverFiled), &first_stop()));
    assert_eq!(never, Decision::PushBack);
    assert!(reason.contains("no report for task T1"), "{reason}");
    let (failed, reason, _) = compose(&done, (&owing(ReportStanding::Failed), &first_stop()));
    assert_eq!(failed, Decision::PushBack);
    assert!(reason.contains("reads quotes"), "{reason}");
}

#[test]
fn compose_a_done_claim_without_a_report_still_waits_and_is_sent_back_only_once() {
    let owing = owing(ReportStanding::NeverFiled);
    let waits = compose(&answered(0.9, 0.9, 0.1), (&owing, &first_stop()));
    assert_eq!(waits.0, Decision::LetThrough);
    let again = compose(&answered(0.9, 0.1, 0.1), (&owing, &second_stop()));
    assert_eq!(again.0, Decision::LetThrough);
}

#[test]
fn compose_a_seat_that_was_sent_back_twice_for_nothing_is_let_through() {
    let pushed = StopFacts {
        earlier_pushes: PUSHES_WITHOUT_DELIVERY,
        ..owing(ReportStanding::NeverFiled)
    };
    let (decision, reason, _) = compose(&answered(0.1, 0.1, 0.1), (&pushed, &first_stop()));
    assert_eq!(decision, Decision::LetThrough);
    assert!(reason.contains("sent back 2 times"), "{reason}");
}

#[test]
fn code_step_a_report_that_passed_lets_the_stop_through_unless_files_changed_since() {
    let passed = StopFacts {
        report: ReportStanding::Passed,
        ..working()
    };
    assert!(matches!(
        code_step(&passed, &first_stop()),
        Step::Settled(Decision::LetThrough, _)
    ));
    let changed = StopFacts {
        report: ReportStanding::Passed,
        ..facts(2, false, false)
    };
    assert!(matches!(
        code_step(&changed, &first_stop()),
        Step::Settled(Decision::PushBack, _)
    ));
}
