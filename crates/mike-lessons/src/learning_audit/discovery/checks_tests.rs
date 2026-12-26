use super::checks::{CheckLog, CheckRun, Family, Tally, tallies};
use super::shell::segments;
use super::steps::Step;
use super::test_steps::{bash, failing};

fn runs(step: &Step) -> Vec<CheckRun> {
    CheckLog::default()
        .read(step, &segments(&step.command))
        .runs
}

fn tally(passed: i64, failed: i64) -> Tally {
    Tally { passed, failed }
}

#[test]
fn tallies_read_the_summary_line_of_each_runner() {
    for (output, family, expected) in [
        (
            "     Summary [   4.1s] 260 tests run: 244 passed (2 slow), 16 failed, 1 skipped",
            Family::CargoTest,
            tally(244, 16),
        ),
        (
            "     Summary [   4.1s] 9/20 tests run: 7 passed, 1 failed, 1 timed out, 0 skipped",
            Family::CargoTest,
            tally(7, 2),
        ),
        (
            "test result: ok. 5 passed; 0 failed; 0 ignored\ntest result: FAILED. 1 passed; 2 failed; 0 ignored",
            Family::CargoTest,
            tally(6, 2),
        ),
        (
            "==== 1 failed, 3 passed, 2 warnings, 1 error in 9.31s ====",
            Family::Pytest,
            tally(3, 2),
        ),
        (
            "\u{1b}[2m      Tests \u{1b}[22m 1 failed | 23 passed (24)",
            Family::JsTest,
            tally(23, 1),
        ),
        (
            "Tests:       2 failed, 8 passed, 10 total",
            Family::JsTest,
            tally(8, 2),
        ),
        ("# pass 12\n# fail 1", Family::JsTest, tally(12, 1)),
        (
            "ok  \texample/a\t0.01s\nFAIL\texample/b\t0.20s",
            Family::GoTest,
            tally(1, 1),
        ),
    ] {
        assert_eq!(tallies(output), [(family, expected)], "{output}");
    }
}

#[test]
fn tallies_ignore_text_that_only_talks_about_results() {
    for output in [
        "the run had 2 failed and 3 passed",
        "copied 3 files in 2.1s",
        "assert!(text.contains(\"test result: FAILED. 0 passed; 1 failed\"))",
    ] {
        assert!(tallies(output).is_empty(), "{output}");
    }
}

#[test]
fn read_finds_the_failure_a_successful_tool_call_hides() {
    let step = bash(
        1,
        "cargo nextest run -p app 2>&1 | tail -3",
        "Summary [ 1.0s] 3 tests run: 2 passed, 1 failed, 0 skipped",
    );
    let found = runs(&step);
    assert_eq!(found.len(), 1);
    assert!(!found[0].passed);
    assert_eq!(found[0].line, "cargo nextest run -p app");
}

#[test]
fn read_does_not_call_a_piped_check_passed_without_its_summary() {
    assert!(runs(&bash(1, "cargo clippy | tail -3", "done")).is_empty());
    assert!(runs(&bash(1, "cargo test", "running")).is_empty());
    assert!(runs(&bash(1, "cargo clippy", "Finished"))[0].passed);
}

#[test]
fn read_blames_an_exit_code_only_on_the_command_that_set_it() {
    let own = failing(bash(1, "cargo test -p app", "Exit code 101"));
    assert!(!runs(&own)[0].passed);
    let later = failing(bash(1, "cargo test -p app; ls /none", "Exit code 2"));
    assert!(runs(&later).is_empty());
}

#[test]
fn read_skips_commands_that_only_mention_a_check() {
    let output = "test result: FAILED. 0 passed; 1 failed";
    assert!(runs(&bash(1, "rg 'cargo test' docs", output)).is_empty());
    assert!(runs(&bash(1, "git commit -m 'run cargo test'", output)).is_empty());
}

#[test]
fn read_accepts_a_project_script_that_prints_a_runner_summary() {
    let found = runs(&bash(
        1,
        "./tools/verify > /tmp/v.log 2>&1; tail -1 /tmp/v.log",
        "Summary [ 9.1s] 40 tests run: 40 passed, 5 skipped",
    ));
    assert_eq!(found[0].family, Family::CargoTest);
    assert!(found[0].passed);
    assert_eq!(found[0].line, "./tools/verify");
}

#[test]
fn read_joins_a_background_check_with_the_output_read_later() {
    let mut log = CheckLog::default();
    let started = bash(
        1,
        "pytest tests",
        "Command running in background with ID: b7abc. Output is being written to: /t/b7abc.output",
    );
    assert!(
        log.read(&started, &segments(&started.command))
            .runs
            .is_empty()
    );
    let read = bash(2, "tail -2 /t/b7abc.output", "2 failed, 5 passed in 3.2s");
    let first = log.read(&read, &segments(&read.command));
    assert_eq!(first.runs[0].line, "pytest tests");
    assert_eq!(first.runs[0].tally, tally(5, 2));
    let again = log.read(&read, &segments(&read.command));
    assert!(again.runs.is_empty());
    assert_eq!(again.reread.as_deref(), Some("pytest tests"));
}

#[test]
fn read_leaves_out_a_call_that_has_no_answer_yet() {
    let step = Step {
        failed: None,
        output: None,
        ..bash(1, "cargo clippy", "")
    };
    assert!(runs(&step).is_empty());
}
