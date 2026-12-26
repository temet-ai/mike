use chrono::{TimeDelta, Utc};
use serde_json::{Value, json};

use super::{Check, Pull, PullState, Verdict};

const HEAD: &str = "01c261d1a1a27ec7c6e144d9b8b55f0ff62c151e";

fn check(name: &str, status: &str, conclusion: &str) -> Value {
    json!({"__typename": "CheckRun", "completedAt": "2026-12-26T14:51:06Z", "conclusion": conclusion,
           "detailsUrl": "https://github.com/x", "name": name, "startedAt": "2026-12-26T14:50:23Z",
           "status": status, "workflowName": "Rust quality"})
}

fn pull(checks: Value, minutes: i64) -> anyhow::Result<Pull> {
    Ok(serde_json::from_value(json!({
        "state": "OPEN", "mergeCommit": null, "headRefOid": HEAD, "headRefName": "wright/fixes",
        "mergeable": "UNKNOWN", "createdAt": Utc::now() - TimeDelta::minutes(minutes),
        "statusCheckRollup": checks,
    }))?)
}

fn verdict(checks: Value, runs: Value, minutes: i64) -> anyhow::Result<Verdict> {
    let runs: Vec<Check> = serde_json::from_value(runs)?;
    Ok(pull(checks, minutes)?.verdict(runs, HEAD, Utc::now()))
}

fn waits(verdict: &Verdict) -> bool {
    matches!(verdict, Verdict::Waiting(_))
}

fn stuck_on(verdict: &Verdict, why: &str) -> bool {
    matches!(verdict, Verdict::Stuck(text) if text.contains(why))
}

#[test]
fn passed_needs_every_check_and_every_workflow_to_have_ended_well() -> anyhow::Result<()> {
    let good = json!([
        check("units", "COMPLETED", "SUCCESS"),
        check("landed through a pull request", "COMPLETED", "SKIPPED"),
        {"__typename": "StatusContext", "context": "ci/other", "state": "SUCCESS"},
    ]);
    let done =
        json!([{"conclusion": "success", "status": "completed", "workflowName": "Rust quality"}]);
    let queued = json!([{"conclusion": "", "status": "queued", "workflowName": "CodeQL"}]);
    assert_eq!(verdict(good.clone(), done, 40)?, Verdict::Passed);
    assert!(waits(&verdict(good.clone(), queued, 40)?));
    assert!(
        waits(&verdict(good, json!([]), 1)?),
        "a check may still be added"
    );
    Ok(())
}

#[test]
fn a_check_that_ended_in_any_other_way_is_a_failure() -> anyhow::Result<()> {
    for conclusion in [
        "FAILURE",
        "CANCELLED",
        "TIMED_OUT",
        "ACTION_REQUIRED",
        "STALE",
        "",
    ] {
        let checks = json!([
            check("lint", "COMPLETED", "SUCCESS"),
            check("units", "COMPLETED", conclusion)
        ]);
        let found = verdict(checks, json!([]), 40)?;
        assert!(
            stuck_on(&found, "Rust quality / units"),
            "{conclusion}: {found:?}"
        );
    }
    let broken =
        json!([{"conclusion": "startup_failure", "status": "completed", "workflowName": "CodeQL"}]);
    let good = json!([check("units", "COMPLETED", "SUCCESS")]);
    assert!(stuck_on(&verdict(good, broken, 40)?, "workflow CodeQL"));
    Ok(())
}

#[test]
fn a_check_run_again_counts_by_its_newest_run() -> anyhow::Result<()> {
    let mut first = check("units", "COMPLETED", "FAILURE");
    first["startedAt"] = json!("2026-12-26T14:00:00Z");
    let second = check("units", "COMPLETED", "SUCCESS");
    for checks in [json!([first, second]), json!([second, first])] {
        assert_eq!(verdict(checks, json!([]), 40)?, Verdict::Passed);
    }
    Ok(())
}

#[test]
fn checks_that_never_start_or_never_end_are_said() -> anyhow::Result<()> {
    let never = "no check has started within 30 minutes";
    for checks in [
        json!([]),
        Value::Null,
        json!([check("units", "QUEUED", "")]),
        json!([check("units", "COMPLETED", "SKIPPED")]),
    ] {
        assert!(waits(&verdict(checks.clone(), json!([]), 29)?));
        assert!(stuck_on(&verdict(checks, json!([]), 31)?, never));
    }
    let running = json!([check("units", "IN_PROGRESS", "")]);
    assert!(waits(&verdict(running.clone(), json!([]), 359)?));
    assert!(stuck_on(
        &verdict(running, json!([]), 361)?,
        "have not ended within 6 hours"
    ));
    Ok(())
}

#[test]
fn another_commit_or_a_conflict_is_never_merged() -> anyhow::Result<()> {
    let good = json!([check("units", "COMPLETED", "SUCCESS")]);
    let moved = pull(good.clone(), 40)?.verdict(Vec::new(), "deadbeef", Utc::now());
    assert!(stuck_on(&moved, HEAD), "{moved:?}");
    let mut conflicting = pull(good, 40)?;
    conflicting.mergeable = "CONFLICTING".to_owned();
    let found = conflicting.verdict(Vec::new(), HEAD, Utc::now());
    assert!(stuck_on(&found, "conflicts with main"));
    Ok(())
}

#[test]
fn the_state_of_a_pull_request_is_read_from_githubs_answer() -> anyhow::Result<()> {
    let mut answer = pull(json!([]), 40)?;
    assert_eq!(answer.state(), PullState::Open);
    answer.state = "CLOSED".to_owned();
    assert_eq!(answer.state(), PullState::Closed);
    answer.state = "MERGED".to_owned();
    assert_eq!(
        answer.state(),
        PullState::Open,
        "merged without a commit yet"
    );
    answer.merge_commit = Some(super::Oid {
        oid: "abc".to_owned(),
    });
    assert_eq!(answer.state(), PullState::Merged("abc".to_owned()));
    Ok(())
}
