use chrono::{Duration, TimeZone, Utc};

use super::{Skip, gate};

fn noon() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 13, 12, 0, 0)
        .single()
        .unwrap_or_else(Utc::now)
}

#[test]
fn gate_outside_window_after_a_day_without_a_pass_and_idle_runs() {
    let ran = Some(noon() - Duration::hours(25));
    assert_eq!(gate(false, ran, noon(), true), None);
}

#[test]
fn gate_outside_window_with_no_pass_ever_and_idle_runs() {
    assert_eq!(gate(false, None, noon(), true), None);
}

#[test]
fn gate_outside_window_after_a_pass_within_a_day_is_outside_window() {
    let ran = Some(noon() - Duration::hours(23));
    assert_eq!(gate(false, ran, noon(), true), Some(Skip::OutsideWindow));
}

#[test]
fn gate_catching_up_while_busy_is_busy() {
    let ran = Some(noon() - Duration::hours(30));
    assert_eq!(gate(false, ran, noon(), false), Some(Skip::Busy));
}

#[test]
fn gate_inside_window_and_idle_runs_even_after_a_recent_pass() {
    let ran = Some(noon() - Duration::hours(1));
    assert_eq!(gate(true, ran, noon(), true), None);
}
