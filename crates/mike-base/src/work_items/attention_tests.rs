use chrono::{DateTime, TimeZone, Utc};

use super::attention::{assess, next_change};
use super::ledger::{GitOutputRow, WorkItemRow, build_ledger};

fn at(hour: u32, minute: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 9, 23, hour, minute, 0)
        .single()
        .unwrap_or_default()
}

fn row(kind: &str, task_id: &str, state: &str, owner: Option<&str>) -> WorkItemRow {
    WorkItemRow {
        kind: kind.into(),
        task_id: task_id.into(),
        description: Some(format!("{task_id} work")),
        owner_agent_id: owner.map(str::to_string),
        state: state.into(),
        launched_at: at(10, 0),
        finished_at: None,
        exit_code: None,
        summary: None,
        last_request_at: Some(at(10, 5)),
        request_count: 3,
        last_edit_at: None,
    }
}

fn kinds(rows: &[WorkItemRow], git: &[GitOutputRow], now: DateTime<Utc>) -> Vec<&'static str> {
    let ledger = build_ledger("s", rows, git);
    let mut kinds: Vec<_> = assess(&ledger, now).into_iter().map(|a| a.kind).collect();
    kinds.sort_unstable();
    kinds
}

#[test]
fn background_job_still_running_while_its_owner_waits_raises_nothing() {
    let rows = vec![row("bash", "bdeploy", "running", None)];
    assert!(kinds(&rows, &[], at(12, 0)).is_empty());
}

#[test]
fn job_or_agent_left_running_when_its_owner_ended_raises_nothing() {
    let rows = vec![
        row("agent", "parent", "completed", None),
        row("agent", "child", "running", Some("parent")),
        row("bash", "bbuild", "running", Some("parent")),
    ];
    assert!(kinds(&rows, &[], at(10, 6)).is_empty());
}

#[test]
fn running_agent_without_a_request_for_fifteen_minutes_is_silent() {
    let rows = vec![
        row("agent", "worker", "running", None),
        row("bash", "bbuild", "running", Some("worker")),
    ];
    assert_eq!(kinds(&rows, &[], at(10, 30)), vec!["agent_silent"]);
}

#[test]
fn silent_agent_keeps_one_subject_across_quiet_periods_so_it_is_mailed_once() {
    let subject = |last_request: DateTime<Utc>, now: DateTime<Utc>| {
        let mut worker = row("agent", "worker", "running", None);
        worker.last_request_at = Some(last_request);
        assess(&build_ledger("s", &[worker], &[]), now)
            .into_iter()
            .map(|a| a.subject)
            .collect::<Vec<_>>()
    };
    assert_eq!(subject(at(10, 5), at(10, 30)), vec!["worker"]);
    assert_eq!(subject(at(11, 0), at(11, 30)), vec!["worker"]);
}

#[test]
fn recent_activity_raises_nothing() {
    let rows = vec![
        row("agent", "worker", "running", None),
        row("bash", "bbuild", "running", Some("worker")),
    ];
    assert!(kinds(&rows, &[], at(10, 10)).is_empty());
}

#[test]
fn agent_that_pushed_and_only_polls_is_flagged_once_per_agent() {
    let mut worker = row("agent", "worker", "running", None);
    worker.last_edit_at = Some(at(10, 1));
    worker.last_request_at = Some(at(10, 25));
    let push = |minute| GitOutputRow {
        agent_id: Some("worker".into()),
        at: at(10, minute),
        text: "   1111111..2222222  main -> main".into(),
    };
    let first = assess(
        &build_ledger("s", &[worker.clone()], &[push(2)]),
        at(10, 26),
    );
    let later = assess(
        &build_ledger("s", &[worker], &[push(2), push(12)]),
        at(10, 26),
    );
    assert_eq!(
        first
            .iter()
            .map(|a| (a.kind, a.subject.as_str()))
            .collect::<Vec<_>>(),
        vec![("landed_polling", "worker")]
    );
    assert_eq!(
        later.iter().map(|a| a.subject.as_str()).collect::<Vec<_>>(),
        vec!["worker"]
    );
}

#[test]
fn finished_work_raises_nothing() {
    let rows = vec![
        row("agent", "worker", "completed", None),
        row("bash", "bdone", "completed", Some("worker")),
    ];
    assert!(kinds(&rows, &[], at(12, 0)).is_empty());
}

#[test]
fn next_change_ignores_background_jobs_and_follows_running_agents() {
    let jobs_only = build_ledger("s", &[row("bash", "bdeploy", "running", None)], &[]);
    assert_eq!(next_change(&jobs_only, at(10, 6)), None);
    let agent = build_ledger("s", &[row("agent", "worker", "running", None)], &[]);
    assert_eq!(next_change(&agent, at(10, 6)), Some(at(10, 20)));
}
