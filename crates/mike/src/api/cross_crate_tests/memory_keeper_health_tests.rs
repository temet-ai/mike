use chrono::Utc;

use crate::api::handlers::CapabilityState;
use crate::memory_keeper::health::capability_row;
use crate::store::persistence::state::workers::WorkerRow;

fn worker(outcome: &str, skip: Option<&str>, error: Option<&str>) -> WorkerRow {
    WorkerRow {
        worker: "memory_keeper".to_owned(),
        last_outcome: Some(outcome.to_owned()),
        last_skip: skip.map(str::to_owned),
        last_error: error.map(str::to_owned),
        last_finished_at: Some(Utc::now()),
        ..WorkerRow::default()
    }
}

#[test]
fn capability_row_with_toggle_off_is_off_with_a_fix() {
    let row = capability_row(true, false, Some(&worker("ran", None, None)));
    assert_eq!(row.state, CapabilityState::Off);
    assert!(row.fix.contains("/settings"));
}

#[test]
fn capability_row_without_persistence_is_off() {
    let row = capability_row(false, true, None);
    assert_eq!(row.state, CapabilityState::Off);
}

#[test]
fn capability_row_with_toggle_on_and_no_worker_is_inert() {
    let row = capability_row(true, true, None);
    assert_eq!(row.state, CapabilityState::Inert);
    assert!(!row.fix.contains("Restart"));
    assert!(row.fix.contains("mike log"));
}

#[test]
fn capability_row_after_failed_build_is_degraded() {
    let failed = worker("failed", None, Some("pool timed out"));
    let row = capability_row(true, true, Some(&failed));
    assert_eq!(row.state, CapabilityState::Degraded);
    assert!(row.detail.contains("pool timed out"));
}

#[test]
fn capability_row_when_lease_held_elsewhere_is_inert() {
    let elsewhere = worker("skipped", Some("lease_held_elsewhere"), None);
    let row = capability_row(true, true, Some(&elsewhere));
    assert_eq!(row.state, CapabilityState::Inert);
    assert!(row.detail.contains("lease"));
}

#[test]
fn capability_row_after_built_pass_is_active() {
    let row = capability_row(true, true, Some(&worker("ran", None, None)));
    assert_eq!(row.state, CapabilityState::Active);
    assert!(row.detail.contains("rebuilt cards"));
}

#[test]
fn capability_row_after_empty_pass_is_active() {
    let row = capability_row(true, true, Some(&worker("ran_empty", None, None)));
    assert_eq!(row.state, CapabilityState::Active);
    assert!(row.detail.contains("no card needed rebuilding"));
}
