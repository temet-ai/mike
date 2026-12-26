use super::says_it_passed;
use crate::dossier::turn_receipts::steps::steps;

fn said(command: &str, output: &str, ended_well: Option<bool>) -> Option<bool> {
    let steps = steps(command)?;
    let at = steps
        .iter()
        .position(|step| step.words.join(" ").contains("cargo test"))?;
    says_it_passed(command, (&steps, at), (output, ended_well))
}

#[test]
fn a_status_that_is_printed_right_after_the_check_settles_it() {
    for (command, line) in [
        ("cargo test > /tmp/log 2>&1; echo \"exit $?\"", "exit "),
        ("cd /x && cargo test >/tmp/log 2>&1; echo exit=$?", "exit="),
        (
            "cargo test > /tmp/log\necho \"tests: $?\"\ntail -3 /tmp/log",
            "tests: ",
        ),
        (
            "cargo test >/tmp/log 2>&1; rc=$?; tail -3 /tmp/log; echo \"rc=$rc\"",
            "rc=",
        ),
        (
            "cargo test | tail -3; echo \"code ${PIPESTATUS[0]}\"",
            "code ",
        ),
        (
            "cargo test | tail -3; echo \"code $pipestatus[1]\"",
            "code ",
        ),
        (
            "set -o pipefail; cargo test | tail -3; echo \"code $?\"",
            "code ",
        ),
    ] {
        let passed = format!("a line\n{line}0\n");
        assert_eq!(said(command, &passed, Some(true)), Some(true), "{command}");
        let failed = format!("a line\n{line}101\n");
        assert_eq!(said(command, &failed, Some(true)), Some(false), "{command}");
    }
}

#[test]
fn a_status_of_something_else_settles_nothing() {
    for command in [
        "cargo test | tail -3; echo \"exit $?\"",
        "cargo test; tail -3 /tmp/log; echo \"exit $?\"",
        "cargo test | tee /tmp/log | tail -3; echo \"exit $?\"",
        "cat x | cargo test; echo \"exit ${PIPESTATUS[0]}\"",
        "if cargo test; then echo \"exit $?\"; fi",
        "cargo test; echo 'exit $?'",
        "cargo test; echo \"exit $? of $name\"",
        "cargo test; echo \"exit $?\"; ls; echo \"exit $?\"",
    ] {
        assert_eq!(said(command, "exit 0\n", Some(true)), None, "{command}");
    }
}

#[test]
fn a_status_of_the_whole_pipeline_proves_a_pass_and_not_whose_failure_it_was() {
    let command = "set -o pipefail; cargo test 2>&1 | grep ok; echo \"exit $?\"";
    assert_eq!(said(command, "exit 0\n", Some(true)), Some(true));
    assert_eq!(said(command, "exit 1\n", Some(true)), None);
    let after = "make x && cargo test > /tmp/log; echo \"exit $?\"";
    assert_eq!(said(after, "exit 0\n", Some(true)), Some(true));
    assert_eq!(said(after, "exit 2\n", Some(true)), None);
    let instead = "make x || cargo test > /tmp/log; echo \"exit $?\"";
    assert_eq!(said(instead, "exit 0\n", Some(true)), None);
}

#[test]
fn a_printed_status_that_is_missing_or_not_the_same_twice_settles_nothing() {
    let command = "cargo test > /tmp/log 2>&1; echo \"exit $?\"";
    assert_eq!(said(command, "nothing here", Some(true)), None);
    assert_eq!(said(command, "exit 0\nexit 101\n", Some(true)), None);
    let bare = "cargo test > /tmp/log 2>&1; echo $?";
    assert_eq!(said(bare, "0\n", Some(true)), Some(true));
    let bare_with_more = "cargo test > /tmp/log 2>&1; echo $?; wc -l < /tmp/log";
    assert_eq!(said(bare_with_more, "0\n0\n", Some(true)), None);
}

#[test]
fn a_status_the_command_ends_with_is_read_from_how_it_ended() {
    for command in [
        "cargo test >/tmp/log 2>&1; rc=$?; tail -3 /tmp/log; exit $rc",
        "cargo test | tail -3; exit ${PIPESTATUS[0]}",
    ] {
        assert_eq!(said(command, "a", Some(true)), Some(true), "{command}");
        assert_eq!(said(command, "a", Some(false)), Some(false), "{command}");
        assert_eq!(said(command, "a", None), None, "{command}");
    }
    let goes_on = "cargo test; rc=$?; exit $rc; echo done";
    assert_eq!(said(goes_on, "a", Some(true)), None);
}
