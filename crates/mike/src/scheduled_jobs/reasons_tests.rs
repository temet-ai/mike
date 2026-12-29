use chrono::Utc;

use super::{Ended, how_it_ended};
use crate::mike_state::failing::Reason;
use crate::store::persistence::scheduled_job_runs::JobRunRow;

fn ended(kind: &str, exit_code: Option<i32>, detail: Option<&str>, output: &str) -> Ended {
    let now = Utc::now();
    how_it_ended(&JobRunRow {
        job_name: "a_job".to_owned(),
        machine_uuid: None,
        trigger: "schedule".to_owned(),
        started_at: now,
        finished_at: now,
        duration_ms: 0,
        result_kind: kind.to_owned(),
        exit_code,
        result_detail: detail.map(str::to_owned),
        output_tail: output.to_owned(),
        consecutive_failures: 0,
        retry_after: None,
    })
}

fn failed(ended_with: &str, lines: &[&str]) -> Ended {
    Ended::Failed(
        lines
            .iter()
            .map(|line| Reason::new(ended_with, *line))
            .collect(),
    )
}

#[test]
fn each_way_a_run_ends_gives_its_reasons() {
    let refused = "database schema does not match this binary (1 applied)";
    for (got, wanted) in [
        (ended("succeeded", Some(0), None, "promoted 3"), Ended::Well),
        (
            ended(
                "alarmed",
                Some(3),
                None,
                "edited: a\n\nedited: b\nfull report: ~/r.json",
            ),
            failed("an alarm (exit code 3)", &["edited: a", "edited: b"]),
        ),
        (
            ended(
                "exited",
                Some(1),
                None,
                "kit-reviews: updated\nkit-reviews: FAILED label\nkit-reviews: FAILED ops\nkit-reviews: log",
            ),
            failed(
                "exit code 1",
                &["kit-reviews: FAILED label", "kit-reviews: FAILED ops"],
            ),
        ),
        (
            ended(
                "exited",
                Some(1),
                None,
                "started\nError: no database\n  caused by: refused",
            ),
            failed("exit code 1", &["Error: no database"]),
        ),
        (
            ended("exited", Some(2), None, "one\ntwo\n\n"),
            failed("exit code 2", &["two"]),
        ),
        (
            ended("exited", Some(2), None, ""),
            failed("exit code 2", &["the run printed nothing"]),
        ),
        (
            ended("timed_out", None, None, "working"),
            failed("", &["it ran past its time limit and was stopped"]),
        ),
        (
            ended("signalled", None, None, "working"),
            failed("", &["it was ended by a signal"]),
        ),
        (
            ended("unrunnable", None, Some("x does not exist"), ""),
            failed("", &["it could not be run: x does not exist"]),
        ),
        (
            ended("unrunnable", None, Some(refused), "x"),
            Ended::NotCounted,
        ),
    ] {
        assert_eq!(got, wanted);
    }
}
