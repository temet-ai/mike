use serde_json::json;
use uuid::Uuid;

use super::*;

fn at(seconds: i64) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(seconds, 0)
}

fn stopped() -> StopRow {
    StopRow {
        id: Some(5),
        item_of_the_rule: None,
        stopped_at: at(100).unwrap_or_default(),
        session_id: 3,
        run_id: "run".into(),
        variant: QUESTION_SET.into(),
        state: json!({"final_message": "I stop here."}),
        answers: Some(json!({WAITING: {"type": "noul", "noul": 0.2}})),
        pushed_back: false,
        asked: None,
        open_question: None,
        answered_at: None,
        reply_id: None,
        replied_at: None,
        open_mail: 0,
        act_id: None,
        acted_at: None,
        heard_at: None,
        own_work_id: None,
        own_work_kind: None,
        own_work_ended_at: None,
        own_work_open: false,
    }
}

fn with_its_own(kind: &str) -> StopRow {
    StopRow {
        own_work_id: Some(12),
        own_work_kind: Some(kind.to_owned()),
        own_work_ended_at: at(400),
        own_work_open: true,
        ..stopped()
    }
}

#[test]
fn a_seat_whose_agent_ended_the_stop_was_waiting_for_it() {
    let row = with_its_own("agent");
    assert_eq!(
        by_its_own_work(&row).map(|s| (s.is_so, s.event)),
        Some((true, "work_item:12".to_owned()))
    );
    assert_eq!(waiting(&row), None);
    let mail_came_first = StopRow {
        heard_at: at(300),
        ..row
    };
    assert_eq!(by_its_own_work(&mail_came_first), None);
}

#[test]
fn a_wait_the_rule_let_through_is_checked_by_what_ended_it() {
    let by_rule = StopRow {
        id: None,
        item_of_the_rule: Some("stop:3/100000".to_owned()),
        answers: None,
        ..with_its_own("agent")
    };
    let mail_came_first = StopRow {
        heard_at: at(300),
        ..by_rule.clone()
    };
    let never_ended = StopRow {
        own_work_id: None,
        own_work_ended_at: None,
        ..by_rule.clone()
    };
    let rows = [by_rule, mail_came_first, never_ended];
    let found = read_own_work(&rows);
    assert_eq!(found.cases.len(), 1);
    assert_eq!(found.cases[0].item, "stop:3/100000");
    assert_eq!(found.cases[0].incumbent, None);
    assert_eq!(found.funnel["waits for an agent by rule"], 3);
    let open = |why: &str| found.funnel.get(why).copied();
    assert_eq!(
        open("by rule, open: a mail came before the agent ended"),
        Some(1)
    );
    assert_eq!(
        open("by rule, open: the agent has not ended the stop"),
        Some(1)
    );
    assert!(read(&rows).funnel.is_empty(), "the model was not asked");
}

#[test]
fn a_command_of_the_seat_is_the_rules_matter_and_stays_out_of_the_fit() {
    let row = with_its_own("bash");
    assert_eq!(by_its_own_work(&row), None);
    assert_eq!(waiting(&row).map(|s| s.is_so), Some(true));
}

#[test]
fn only_what_the_seats_own_agent_ended_is_a_case_of_the_fit() {
    let rows = [with_its_own("agent"), with_its_own("bash"), stopped()];
    let found = read_own_work(&rows);
    assert_eq!(found.cases.len(), 1);
    assert_eq!(found.cases[0].axis, WAITING);
    assert_eq!(found.cases[0].target, "true");
    assert_eq!(found.funnel["stops asked about"], 3);
}

#[test]
fn a_seat_that_did_nothing_until_its_question_was_answered_was_waiting() {
    let question = Uuid::from_u128(1);
    let row = StopRow {
        open_question: Some(question),
        answered_at: at(300),
        act_id: Some(9),
        acted_at: at(320),
        open_mail: 1,
        ..stopped()
    };
    let shown = waiting(&row);
    assert_eq!(
        shown.as_ref().map(|s| (s.is_so, s.known_at)),
        Some((true, at(300).unwrap_or_default()))
    );
    assert_eq!(shown, unanswered(&row));
    let went_on = StopRow {
        acted_at: at(200),
        ..row
    };
    assert_eq!((waiting(&went_on), unanswered(&went_on)), (None, None));
}

#[test]
fn a_reply_to_its_mail_shows_a_wait_and_leaves_the_question_open() {
    let row = StopRow {
        reply_id: Some(Uuid::from_u128(77)),
        replied_at: at(400),
        open_mail: 1,
        ..stopped()
    };
    assert_eq!(
        waiting(&row).map(|s| s.event),
        Some(format!("message:{}", Uuid::from_u128(77)))
    );
    assert_eq!(unanswered(&row), None);
}

#[test]
fn work_after_a_push_counts_only_when_nothing_arrived_in_between() {
    let pushed = StopRow {
        pushed_back: true,
        act_id: Some(9),
        acted_at: at(200),
        ..stopped()
    };
    assert_eq!(by_its_own_work(&pushed).map(|s| s.is_so), Some(false));
    assert_eq!(waiting(&pushed), None);
    let its_job_still_ran = StopRow {
        own_work_open: true,
        ..pushed.clone()
    };
    assert_eq!(by_its_own_work(&its_job_still_ran), None);
    let told = StopRow {
        heard_at: at(150),
        ..pushed.clone()
    };
    assert_eq!(by_its_own_work(&told), None);
    let unpushed = StopRow {
        pushed_back: false,
        ..pushed
    };
    assert_eq!(by_its_own_work(&unpushed), None);
}

#[test]
fn no_open_question_is_a_no_only_for_a_seat_that_asks_with_the_tool() {
    let answered = StopRow {
        asked: Some(vec![Uuid::from_u128(1)]),
        ..stopped()
    };
    assert_eq!(unanswered(&answered).map(|s| s.is_so), Some(false));
    assert_eq!(unanswered(&stopped()), None);
    let in_words = StopRow {
        state: json!({"final_message": "Which file do you mean?"}),
        ..answered.clone()
    };
    assert_eq!(unanswered(&in_words), None);
    let open_mail = StopRow {
        open_mail: 1,
        ..answered
    };
    assert_eq!(unanswered(&open_mail), None);
}

#[test]
fn a_silent_stop_settles_nothing_and_is_counted() {
    let found = read(&[stopped()]);
    assert!(found.cases.is_empty());
    assert_eq!(found.funnel["stops asked about"], 1);
}

#[test]
fn a_case_keeps_what_mike_answered_then() {
    let row = StopRow {
        reply_id: Some(Uuid::from_u128(77)),
        replied_at: at(400),
        ..stopped()
    };
    let found = read(&[row]);
    assert_eq!(found.cases.len(), 1);
    assert_eq!(found.cases[0].incumbent.as_deref(), Some("false"));
    assert_eq!(found.cases[0].target, "true");
}

#[test]
fn an_answer_to_an_older_question_is_no_incumbent_and_can_be_asked_again() {
    let row = StopRow {
        variant: "fleet_stop_check_v1".into(),
        reply_id: Some(Uuid::from_u128(77)),
        replied_at: at(400),
        ..stopped()
    };
    let found = read(&[row]);
    assert_eq!(found.cases[0].incumbent, None);
    let ask = found.cases[0].ask.clone().unwrap_or_default();
    assert!(ask["questions"].get(WAITING).is_some());
}
