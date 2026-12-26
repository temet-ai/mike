use chrono::{TimeDelta, Utc};
use serde_json::{Value, json};

use super::{Pull, PullState, Run, Verdict};

const HEAD: &str = "01c261d1a1a27ec7c6e144d9b8b55f0ff62c151e";

fn check(name: &str, status: &str, conclusion: &str) -> Value {
    json!({"__typename": "CheckRun", "completedAt": "2026-12-26T14:51:06Z", "conclusion": conclusion,
           "detailsUrl": "https://github.com/x", "name": name, "startedAt": "2026-12-26T14:50:23Z",
           "status": status, "workflowName": "Rust quality"})
}

fn run(workflow: &str, status: &str, conclusion: &str, created: &str) -> Value {
    json!({"conclusion": conclusion, "status": status, "workflowName": workflow,
           "event": "pull_request", "createdAt": created})
}

fn pull(checks: Value, minutes: i64) -> anyhow::Result<Pull> {
    Ok(serde_json::from_value(json!({
        "state": "OPEN", "mergeCommit": null, "headRefOid": HEAD, "headRefName": "wright/fixes",
        "mergeable": "MERGEABLE", "createdAt": Utc::now() - TimeDelta::minutes(minutes),
        "statusCheckRollup": checks,
    }))?)
}

fn verdict(checks: Value, runs: Value, minutes: i64) -> anyhow::Result<Verdict> {
    let runs: Vec<Run> = serde_json::from_value(runs)?;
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
    let done = json!([run(
        "Rust quality",
        "completed",
        "success",
        "2026-12-26T14:50:00Z"
    )]);
    let queued = json!([run("CodeQL", "queued", "", "2026-12-26T14:50:00Z")]);
    assert_eq!(verdict(good.clone(), done, 40)?, Verdict::Passed);
    assert!(waits(&verdict(good.clone(), queued, 40)?));
    assert!(
        waits(&verdict(good, json!([]), 9)?),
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
    Ok(())
}

#[test]
fn a_workflow_that_failed_without_a_job_is_a_failure() -> anyhow::Result<()> {
    let good = json!([check("units", "COMPLETED", "SUCCESS")]);
    for conclusion in ["failure", "startup_failure", "action_required", "cancelled"] {
        let runs = json!([run(
            "Rust quality",
            "completed",
            conclusion,
            "2026-12-26T14:50:00Z"
        )]);
        let found = verdict(good.clone(), runs, 40)?;
        assert!(
            stuck_on(&found, "workflow Rust quality"),
            "{conclusion}: {found:?}"
        );
    }
    let failed = json!([check("units", "COMPLETED", "FAILURE")]);
    let runs = json!([run(
        "Rust quality",
        "completed",
        "failure",
        "2026-12-26T14:50:00Z"
    )]);
    let once = Verdict::Stuck("these checks failed: Rust quality / units".to_owned());
    assert_eq!(verdict(failed, runs, 40)?, once);
    let again = json!([
        run(
            "Rust quality",
            "completed",
            "success",
            "2026-12-26T15:10:00Z"
        ),
        run(
            "Rust quality",
            "completed",
            "cancelled",
            "2026-12-26T14:50:00Z"
        ),
    ]);
    assert_eq!(verdict(good, again, 40)?, Verdict::Passed);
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
    let mut waiting = check("units", "QUEUED", "");
    waiting["startedAt"] = json!("0001-01-01T00:00:00Z");
    let lint = check("lint", "COMPLETED", "SUCCESS");
    let found = verdict(json!([lint, second, waiting]), json!([]), 40)?;
    assert!(waits(&found), "the new run has not ended: {found:?}");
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
    for answer in ["UNKNOWN", ""] {
        let mut unknown = pull(good.clone(), 40)?;
        unknown.mergeable = answer.to_owned();
        let found = unknown.verdict(Vec::new(), HEAD, Utc::now());
        assert!(waits(&found), "tests may not have run: {found:?}");
    }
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
