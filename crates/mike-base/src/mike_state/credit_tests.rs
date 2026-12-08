use chrono::{TimeDelta, Utc};

use super::*;

#[test]
fn credit_scope_is_sixteen_hex_and_never_the_key() {
    let scope = credit_scope("sk-or-v1-secret");
    assert_eq!(scope.len(), 16);
    assert!(scope.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(!scope.contains("secret"));
    assert_eq!(scope, credit_scope("sk-or-v1-secret"));
    assert_ne!(scope, credit_scope("sk-or-v1-other"));
}

#[test]
fn out_of_credit_older_than_fifteen_minutes_reads_unknown() {
    let now = Utc::now();
    let fresh = Observation {
        credit: Credit::OutOfCredit,
        at: now - TimeDelta::minutes(14),
    };
    let stale = Observation {
        credit: Credit::OutOfCredit,
        at: now - TimeDelta::minutes(16),
    };
    assert_eq!(effective(Some(fresh), now), Some(Credit::OutOfCredit));
    assert_eq!(effective(Some(stale), now), None);
}

#[test]
fn a_later_answer_on_the_scope_clears_out_of_credit() {
    forget_for_tests();
    let now = Utc::now();
    observe_at("aaaa", Credit::OutOfCredit, now - TimeDelta::minutes(2));
    assert!(!admits("aaaa"));
    observe_at("aaaa", Credit::Answering, now);
    assert!(admits("aaaa"));
    observe_at("aaaa", Credit::OutOfCredit, now - TimeDelta::minutes(1));
    assert!(admits("aaaa"));
    assert!(admits("bbbb"));
}
