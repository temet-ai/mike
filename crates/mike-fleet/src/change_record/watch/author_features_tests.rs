use chrono::Duration;

use super::*;
use crate::change_record::watch::author::Window;

fn run(session: i64, command: &str, from: i64, to: Option<i64>) -> ShellRun {
    let at = |seconds: i64| DateTime::UNIX_EPOCH + Duration::seconds(seconds);
    ShellRun {
        session_id: session,
        tool_use_id: session * 10,
        started: at(from),
        finished: to.map(at),
        names_checkout: false,
        command: Some(command.to_owned()),
        cwd: None,
    }
}

fn numbers(runs: &[ShellRun]) -> Value {
    let facts = Facts {
        path: "crates/alpha/a.rs",
        calls: &[],
        runs,
        after: None,
        changed: Window {
            from: DateTime::UNIX_EPOCH + Duration::seconds(100),
            to: DateTime::UNIX_EPOCH + Duration::seconds(110),
        },
    };
    learning(&[3, 7], &facts)[WHO].clone()
}

#[test]
fn each_candidate_has_the_same_numbers_and_the_open_answer_its_own() {
    let found = numbers(&[
        run(3, "ls crates/alpha", 104, Some(109)),
        run(7, "sed -i s/a/b/ crates/alpha/a.rs", 90, None),
    ]);
    assert_eq!(found["opt/s3/names_folder"], 1.0);
    assert_eq!(found["opt/s3/names_name"], 0.0);
    assert_eq!(found["opt/s3/overlap"], 0.5);
    assert_eq!(found["opt/s3/running"], 0.0);
    assert_eq!(found["opt/s7/names_path"], 1.0);
    assert_eq!(found["opt/s7/only_namer"], 1.0);
    assert_eq!(found["opt/s7/overlap"], 1.0);
    assert_eq!(found["opt/s7/running"], 1.0);
    assert_eq!(found["opt/unknown/none"], 1.0);
    assert_eq!(found["opt/unknown/nobody_names"], 0.0);
}

#[test]
fn a_command_that_ended_before_the_change_counts_for_nothing() {
    let found = numbers(&[run(7, "sed -i s/a/b/ crates/alpha/a.rs", 10, Some(20))]);
    assert_eq!(found["opt/s7/names_path"], 0.0);
    assert_eq!(found["opt/s7/runs"], 0.0);
    assert_eq!(found["opt/unknown/nobody_names"], 1.0);
}
