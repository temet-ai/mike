use std::time::{Duration, Instant};

use super::RemindGate;

#[test]
fn remind_gate_first_pass_after_start_runs() {
    let start = Instant::now();
    let gate = RemindGate::new(start);
    assert!(gate.due(None, start));
}

#[test]
fn remind_gate_no_new_commit_within_backstop_skips() {
    let start = Instant::now();
    let mut gate = RemindGate::new(start);
    gate.reminded(Some(5), start);
    for secs in (30..600).step_by(30) {
        let now = start + Duration::from_secs(secs);
        gate.note_ignored(0, now);
        assert!(
            !gate.due(Some(5), now),
            "reminded again at {secs}s with no new commit"
        );
    }
}

#[test]
fn remind_gate_new_commit_after_ignore_runs() {
    let start = Instant::now();
    let mut gate = RemindGate::new(start);
    gate.reminded(Some(5), start);
    let later = start + Duration::from_secs(30);
    assert!(gate.due(Some(6), later));
    gate.reminded(Some(6), later);
    assert!(!gate.due(Some(6), later + Duration::from_secs(30)));
}

#[test]
fn remind_gate_no_ignore_within_a_day_never_runs() {
    let start = Instant::now();
    let mut gate = RemindGate::new(start);
    gate.reminded(Some(5), start);
    let day_later = start + Duration::from_secs(24 * 60 * 60);
    assert!(!gate.due(Some(9), day_later));
    assert!(!gate.due(None, day_later + Duration::from_secs(3600)));
    gate.note_ignored(1, day_later);
    assert!(gate.due(Some(9), day_later));
}

#[test]
fn remind_gate_an_hour_of_settle_passes_without_commits_stays_under_idle_poll_rate() {
    let start = Instant::now();
    let mut gate = RemindGate::new(start);
    let mut runs = 0;
    for secs in (0..3600).step_by(30) {
        let now = start + Duration::from_secs(secs);
        if gate.due(Some(5), now) {
            runs += 1;
            gate.reminded(Some(5), now);
        }
    }
    assert!(
        runs <= 6,
        "the reminder ran {runs} times in an hour with no commit"
    );
}
