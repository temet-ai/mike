use chrono::TimeZone;

use super::*;

const WORDS: &str = "your plan has ended or a payment is past due";

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 27, 14, 56, 0)
        .single()
        .unwrap_or_else(Utc::now)
}

fn at(minutes: i64) -> DateTime<Utc> {
    t0() + TimeDelta::minutes(minutes)
}

fn refused() -> Result<Value, LlmError> {
    Err(LlmError::AccountRefused {
        status: 403,
        ran: true,
        message: WORDS.to_owned(),
    })
}

fn limited() -> Result<Value, LlmError> {
    Err(LlmError::UsageLimited {
        ran: true,
        wait_secs: 0,
        message: String::new(),
    })
}

fn held() -> AccountHold {
    let hold = AccountHold::default();
    hold.settle(&refused(), t0());
    hold
}

fn retry(hold: &AccountHold, minutes: i64) -> anyhow::Result<Retry> {
    hold.claim_retry(at(minutes), Some("org/a"))
        .ok_or_else(|| anyhow::anyhow!("no retry at minute {minutes}"))
}

#[test]
fn many_refused_calls_give_one_notice_with_the_start_and_the_fix() -> anyhow::Result<()> {
    let hold = AccountHold::default();
    let notices: Vec<AccountNotice> = (0..50)
        .filter_map(|minute| hold.settle(&refused(), at(minute)))
        .collect();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].kind, NoticeKind::Down);
    for part in [
        "2026-12-27 14:56 UTC",
        "HTTP 403",
        WORDS,
        SIGN_IN,
        BILLING_PAGE,
    ] {
        assert!(notices[0].message.contains(part), "{}", notices[0].message);
    }
    let back = hold.settle_retry(retry(&hold, 50)?, &Ok(Value::Null), at(50));
    assert!(back.is_some_and(|notice| notice.kind == NoticeKind::Recovered));
    assert!(hold.admit().is_ok());
    Ok(())
}

#[test]
fn admit_refuses_ordinary_calls_however_long_the_refusal_lasts() {
    let hold = held();
    assert!(matches!(
        hold.admit(),
        Err(LlmError::AccountRefused {
            status: 403,
            ran: false,
            ..
        })
    ));
    for outcome in [Ok(Value::Null), limited(), Err(LlmError::Timeout)] {
        assert_eq!(hold.settle(&outcome, at(60)), None);
        assert!(hold.admit().is_err());
    }
}

#[test]
fn claim_retry_gives_one_retry_when_the_wait_is_over() {
    let hold = held();
    assert!(AccountHold::default().claim_retry(at(0), None).is_none());
    assert!(hold.claim_retry(at(29), Some("org/a")).is_none());
    assert!(hold.claim_retry(at(30), Some("org/a")).is_some());
    assert!(hold.claim_retry(at(30), Some("org/a")).is_none());
    assert!(hold.claim_retry(at(59), None).is_none());
    assert!(hold.claim_retry(at(60), None).is_some());
}

#[test]
fn claim_retry_gives_one_retry_when_the_account_changes_and_none_when_first_learned() {
    let hold = held();
    assert!(hold.claim_retry(at(1), Some("org/a")).is_none());
    assert!(hold.claim_retry(at(2), None).is_none());
    assert!(hold.claim_retry(at(3), Some("org/b")).is_some());
    assert!(hold.claim_retry(at(4), Some("org/b")).is_none());
    assert!(hold.claim_retry(at(33), Some("org/b")).is_some());
}

#[test]
fn claim_retry_waits_for_the_usage_limit_and_keeps_the_change_for_later() {
    let hold = held();
    assert!(hold.claim_retry(at(1), Some("org/a")).is_none());
    limit::GATE.limited(Instant::now());
    assert!(hold.claim_retry(at(40), Some("org/b")).is_none());
    limit::GATE.answered();
    assert!(hold.claim_retry(at(2), Some("org/b")).is_some());
}

#[test]
fn settle_retry_ends_the_refusal_only_on_an_answer_or_a_usage_limit() -> anyhow::Result<()> {
    for outcome in [Ok(Value::Null), limited()] {
        let hold = held();
        assert!(
            hold.settle_retry(retry(&hold, 30)?, &outcome, at(30))
                .is_some()
        );
        assert_eq!(hold.current(), None);
    }
    for outcome in [
        refused(),
        Err(LlmError::Timeout),
        Err(LlmError::Transport("connection reset".to_owned())),
    ] {
        let hold = held();
        assert_eq!(hold.settle_retry(retry(&hold, 30)?, &outcome, at(30)), None);
        assert!(hold.current().is_some_and(|held| held.since == t0()));
        assert!(hold.claim_retry(at(59), Some("org/a")).is_none());
    }
    Ok(())
}

#[test]
fn restore_ignores_a_row_that_is_not_a_refusal() {
    let hold = AccountHold::default();
    hold.restore(&LinkRow {
        failing_since: Some(t0()),
        last_failure: Some(json!({"kind": "transport"})),
        ..LinkRow::default()
    });
    assert_eq!(hold.current(), None);
}
