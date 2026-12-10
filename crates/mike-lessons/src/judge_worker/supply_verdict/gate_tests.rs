use chrono::{Duration, Utc};

use super::MachineGate;
use crate::judge_worker::supply_verdict::Pass;

fn failed_pass() -> Pass {
    Pass {
        failed: 2,
        ..Pass::default()
    }
}

#[test]
fn credential_failure_holds_at_once_and_doubles_each_time() {
    let gate = MachineGate::new();
    let now = Utc::now();
    let credential = Pass {
        credential_failed: true,
        ..Pass::default()
    };
    gate.after_pass(&credential, now);
    assert!(gate.holding(now + Duration::minutes(59)));
    assert!(!gate.holding(now + Duration::minutes(61)));
    let later = now + Duration::hours(2);
    gate.after_pass(&credential, later);
    assert!(gate.holding(later + Duration::minutes(119)));
    assert!(!gate.holding(later + Duration::minutes(121)));
}

#[test]
fn three_passes_with_failures_and_no_verdict_hold_the_gate() {
    let gate = MachineGate::new();
    let now = Utc::now();
    gate.after_pass(&failed_pass(), now);
    gate.after_pass(&failed_pass(), now);
    assert!(!gate.holding(now));
    gate.after_pass(&failed_pass(), now);
    assert!(gate.holding(now));
}

#[test]
fn a_judged_verdict_clears_the_count() {
    let gate = MachineGate::new();
    let now = Utc::now();
    gate.after_pass(&failed_pass(), now);
    gate.after_pass(&failed_pass(), now);
    gate.after_pass(
        &Pass {
            judged: 1,
            failed: 1,
            ..Pass::default()
        },
        now,
    );
    gate.after_pass(&failed_pass(), now);
    assert!(!gate.holding(now));
}

#[test]
fn an_idle_or_rate_limited_pass_is_not_a_strike() {
    let gate = MachineGate::new();
    let now = Utc::now();
    for _ in 0..5 {
        gate.after_pass(&Pass::default(), now);
        gate.after_pass(
            &Pass {
                rate_limited: true,
                failed: 1,
                ..Pass::default()
            },
            now,
        );
    }
    assert!(!gate.holding(now));
}
