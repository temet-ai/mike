use chrono::{DateTime, TimeZone, Utc};

use super::{Failing, PassKind, Reason, Repeated, WorkerFailing, same_reason};

fn at(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, hour, minute, 0)
        .single()
        .unwrap_or_default()
}

fn failures(of: &[(DateTime<Utc>, &str)]) -> Failing {
    of.iter().fold(Failing::default(), |before, (at, error)| {
        Failing::after(&before, &Reason::lines_of(error), *at)
    })
}

fn counted(shown: &[Repeated]) -> Vec<(&str, u32, DateTime<Utc>)> {
    shown
        .iter()
        .map(|r| (r.reason.text.as_str(), r.times, r.since))
        .collect()
}

#[test]
fn three_different_reasons_raise_nothing() {
    let failing = failures(&[
        (at(1, 1, 0), "connection refused"),
        (at(1, 2, 0), "no such table"),
        (at(1, 3, 0), "disk is full"),
    ]);
    assert_eq!(failing.first_at, Some(at(1, 1, 0)));
    assert!(failing.shown().is_empty(), "{failing:?}");
}

#[test]
fn one_reason_three_times_over_an_hour_is_raised_with_its_count_and_start() {
    let twice = failures(&[(at(1, 1, 0), "disk is full"), (at(1, 3, 0), "disk is full")]);
    assert!(twice.shown().is_empty());
    let within_an_hour = failures(&[
        (at(1, 1, 0), "disk is full"),
        (at(1, 1, 20), "disk is full"),
        (at(1, 1, 59), "disk is full"),
    ]);
    assert!(within_an_hour.shown().is_empty());
    let raised = Failing::after(
        &within_an_hour,
        &Reason::lines_of("disk is full"),
        at(1, 2, 0),
    );
    assert_eq!(counted(&raised.shown()), [("disk is full", 4, at(1, 1, 0))]);
}

#[test]
fn numbers_times_and_ids_do_not_make_a_reason_different() {
    for (one, other) in [
        (
            "canceling statement at line 3523",
            "canceling  statement at line 87",
        ),
        ("took 5.2s, limit 300ms", "took 1m30s, limit 2h"),
        (
            "run 0190c2a0-1111-7abc-8def-0123456789ab",
            "run 11111111-2222-3333-4444-555555555555",
        ),
        ("commit 958da0efc is gone", "commit bef4e07c2 is gone"),
        (
            "written again: /p/mike-lessons.md (old text: /s/retired/aa11bb22cc33-0123456789ab.md)",
            "written again: /p/mike-lessons.md (old text: /s/retired/aa11bb22cc33-ba9876543210.md)",
        ),
        (
            "no row since 2026-12-01T10:00:00Z",
            "no row since 2026-12-29 03:31:07.5+00:00",
        ),
        ("rate 3% exceeds 1.5%", "rate 2.75% exceeds 1.5%"),
        (
            "filter rule \"x\" has not applied since 14 Dec",
            "filter rule \"x\" has not applied since 1 Nov 2026",
        ),
        ("size=12 (3/10)", "size=9 (4/11)"),
    ] {
        assert_eq!(same_reason(one), same_reason(other), "{one}");
    }
}

#[test]
fn status_codes_make_a_reason_different() {
    for (one, other) in [
        ("answered HTTP 402", "answered HTTP 500"),
        ("answered HTTP/1.1 402", "answered HTTP/1.1 500"),
        ("status: 402", "status: 500"),
        ("exit code 1", "exit code 3"),
        ("exit status 1", "exit status 3"),
        ("SQLSTATE 57014", "SQLSTATE 57P01"),
        (
            "edited by hand: /a/memory.md",
            "edited by hand: /b/memory.md",
        ),
        ("no model claude-opus-5", "no model claude-opus-4"),
        ("the word defaced", "the word effaced"),
    ] {
        assert_ne!(same_reason(one), same_reason(other), "{one}");
    }
    let one = Failing::after(
        &Failing::default(),
        &[Reason::new("exit code 1", "x")],
        at(1, 1, 0),
    );
    let two = Failing::after(&one, &[Reason::new("exit code 3", "x")], at(1, 2, 0));
    assert_eq!(
        two.latest[0].times, 1,
        "the way a run ended is part of its reason"
    );
}

#[test]
fn a_raised_failure_outlives_a_different_one_and_ends_with_a_good_run() {
    let mut held = WorkerFailing::default();
    for hour in [1, 2, 3] {
        held.finished(PassKind::Scheduled, Some("disk is full"), at(1, hour, 0));
    }
    held.finished(PassKind::Scheduled, Some("no such table"), at(1, 4, 0));
    let failing = held.scheduled.clone().unwrap_or_default();
    assert_eq!(
        counted(&failing.shown()),
        [("disk is full", 3, at(1, 1, 0))]
    );
    assert_eq!(
        failing.differing_latest(),
        [Reason::new("", "no such table")]
    );
    held.finished(PassKind::Scheduled, None, at(1, 5, 0));
    assert_eq!(held, WorkerFailing::default());
}

#[test]
fn reasons_that_overlap_are_counted_one_by_one() {
    let failing = failures(&[
        (at(1, 1, 0), "a\nb"),
        (at(1, 2, 0), "b\nc\nc"),
        (at(1, 3, 0), "c\nb"),
        (at(1, 4, 0), "c\nd"),
    ]);
    assert_eq!(counted(&failing.shown()), [("c", 3, at(1, 2, 0))]);
    assert_eq!(
        counted(&failing.raised),
        [("b", 3, at(1, 1, 0)), ("c", 3, at(1, 2, 0))]
    );
    assert!(failing.differing_latest().is_empty());
}

#[test]
fn reasons_that_take_turns_raise_nothing() {
    let failing = failures(&[
        (at(1, 1, 0), "a"),
        (at(1, 2, 0), "b"),
        (at(1, 3, 0), "a"),
        (at(1, 4, 0), "b"),
        (at(1, 5, 0), "a"),
    ]);
    assert!(failing.shown().is_empty(), "{failing:?}");
}

#[test]
fn questions_that_fail_in_one_pass_are_counted_one_by_one() {
    const TIMEOUT: &str = "database error: error returned from database: canceling statement due to statement timeout at line 3523";
    let answers = format!("correction_classifier/answers_turn: {TIMEOUT}");
    let step = format!("fleet_effort/step_*: {TIMEOUT}");
    let both = format!("{answers}\n{step}");
    let mut passes: Vec<(DateTime<Utc>, &str)> = (14..22)
        .map(|hour| (at(28, hour, 4), answers.as_str()))
        .collect();
    let third = failures(&passes[..3]);
    assert_eq!(
        counted(&third.shown()),
        [(answers.as_str(), 3, at(28, 14, 4))]
    );
    passes.push((at(28, 22, 6), &both));
    passes.push((at(28, 23, 7), &both));
    let tenth = failures(&passes);
    assert_eq!(
        counted(&tenth.shown()),
        [(answers.as_str(), 10, at(28, 14, 4))]
    );
    passes.push((at(29, 0, 9), &step));
    let last = failures(&passes);
    assert_eq!(counted(&last.shown()), [(step.as_str(), 3, at(28, 22, 6))]);
}
