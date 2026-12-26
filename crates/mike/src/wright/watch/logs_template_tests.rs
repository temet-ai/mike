use serde_json::json;

use super::*;

fn template(message: &str) -> String {
    event(message, &Value::Null)
}

fn same(a: &str, b: &str) {
    assert_eq!(template(a), template(b));
}

fn apart(a: &str, b: &str) {
    assert_ne!(template(a), template(b));
}

#[test]
fn a_message_keeps_its_words_and_loses_its_numbers() {
    assert_eq!(
        template("timeout after 3000 ms\nmore"),
        "timeout after N ms"
    );
    assert_eq!(
        template("task panicked at src/x.rs:41:7"),
        "task panicked at src/x.rs:N:N"
    );
}

#[test]
fn lines_of_one_statement_with_other_values_are_one_group() {
    same(
        "request sent past mike method=\"GET\" path=\"/v1/a\" reason=\"leg_down\" status=200",
        "request sent past mike method=\"POST\" path=\"/v1/b/c\" reason=\"leg_down\" status=503",
    );
    same(
        "Direct to upstream (NOT captured) path=/v1/sessions/cse_011NENdMjukJ",
        "Direct to upstream (NOT captured) path=/v1/sessions/cse_099PNBPtNTNc",
    );
    same(
        "Unable to remove: Error { kind: WatchNotFound, paths: [\"/a/.tmpaU1\"] }",
        "Unable to remove: Error { kind: WatchNotFound, paths: [\"/b/.tmpKm2\"] }",
    );
    same(
        "session 0b1f1d5d-8105-f962 has no launch",
        "session 4c9eefaf-332a-402c has no launch",
    );
}

#[test]
fn another_failing_thing_table_or_error_is_another_group() {
    apart(
        "change record: changed paths could not be read",
        "change record: the branch refs could not be read",
    );
    apart(
        "INSERT INTO eval.rates (rollup_id, …",
        "INSERT INTO steering.threshold_pass_runs (rollup_id, …",
    );
    apart(
        "worker pass failed worker=a1 error=pool timed out",
        "worker pass failed worker=a1 error=relation does not exist",
    );
    apart(
        "request sent past mike reason=\"leg_down\"",
        "request sent past mike reason=\"breaker_open\"",
    );
}

#[test]
fn an_equals_sign_inside_words_is_no_field() {
    assert_eq!(template("a == b failed at x=1"), "a == b failed at");
    assert_eq!(template("Ratio A=3 is off"), "Ratio A=N is off");
}

#[test]
fn event_a_logged_error_tells_two_failures_of_one_statement_apart() {
    let failed = |error: &str| event("session input failed", &json!({ "error": error }));
    assert_eq!(
        failed("database error: deadlock detected at line 335"),
        "session input failed error=database error: deadlock detected at line N"
    );
    assert_ne!(failed("deadlock detected"), failed("lock timeout"));
    assert_eq!(
        failed("Project `kit` is ambiguous. It matches: kit (1)"),
        failed("Project `lab` is ambiguous. It matches: lab (2); lab (3)")
    );
}

#[test]
fn event_reads_the_error_the_same_from_text_and_from_a_logged_field() {
    assert_eq!(
        event(
            "worker pass failed worker=a1 error=pool timed out",
            &Value::Null
        ),
        event("worker pass failed", &json!({"error": "pool timed out"}))
    );
}

#[test]
fn parts_splits_the_statement_from_its_failure() {
    assert_eq!(
        parts("worker pass failed reason=down error=timed out"),
        ("worker pass failed", " reason=down error=timed out")
    );
    assert_eq!(parts("worker pass failed"), ("worker pass failed", ""));
}

#[test]
fn one_text_keeps_the_words_that_never_change() {
    let one = |said: &[&str]| one_text(&said.iter().copied().collect());
    assert_eq!(
        one(&[
            "change record: main could not be read",
            "change record: tether could not be read"
        ])
        .as_deref(),
        Some("change record: … could not be read")
    );
    assert_eq!(
        one(&[
            "the scan of mike took long",
            "the scan of mike took long again"
        ])
        .as_deref(),
        Some("the scan of mike took long …")
    );
    assert_eq!(one(&["only one text"]), None);
    assert_eq!(one(&["pool timed out", "relation is missing"]), None);
}
