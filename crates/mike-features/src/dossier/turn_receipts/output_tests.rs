use super::says_it_passed;
use crate::dossier::turn_receipts::steps::steps;

const NEXTEST_OK: &str = "     Summary [   2.104s] 41 tests run: 41 passed (1 slow), 3 skipped";
const NEXTEST_BAD: &str =
    "     Summary [   2.104s] 41 tests run: 40 passed, 1 failed, 3 skipped\nerror: test run failed";
const CARGO_OK: &str =
    "test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out";
const BUILT: &str = "    Finished `dev` profile [unoptimized] target(s) in 1.20s";

fn said(command: &str, program: &str, output: &str) -> Option<bool> {
    let steps = steps(command)?;
    let at = steps
        .iter()
        .position(|step| step.words.join(" ").contains(program))?;
    says_it_passed(&steps, at, output)
}

#[test]
fn a_summary_of_the_whole_run_settles_it_behind_any_filter_that_only_drops_lines() {
    for filter in [
        "tail -5",
        "grep Summary",
        "tail -20 | grep -E 'Summary|FAIL'",
        "head -50",
    ] {
        let command = format!("cd /x && cargo nextest run -p a 2>&1 | {filter}");
        assert_eq!(
            said(&command, "nextest", NEXTEST_OK),
            Some(true),
            "{filter}"
        );
        assert_eq!(
            said(&command, "nextest", NEXTEST_BAD),
            Some(false),
            "{filter}"
        );
    }
    let rewritten = "cargo nextest run 2>&1 | sed 's/failed/passed/'";
    assert_eq!(said(rewritten, "nextest", NEXTEST_OK), None);
    assert_eq!(
        said(
            "pytest -q | tail -1",
            "pytest",
            "12 passed, 2 warnings in 0.52s"
        ),
        Some(true)
    );
    assert_eq!(
        said(
            "pytest | tail -1",
            "pytest",
            "== 1 failed, 11 passed in 0.52s =="
        ),
        Some(false)
    );
}

#[test]
fn a_run_that_was_cut_short_or_ran_nothing_did_not_pass() {
    let command = "cargo nextest run | tail -3";
    let cancelled = "Summary [ 1.0s] 12/41 tests run: 12 passed, 0 skipped";
    assert_eq!(said(command, "nextest", cancelled), Some(false));
    let nothing = "Summary [ 0.0s] 0 tests run: 0 passed, 41 skipped";
    assert_eq!(said(command, "nextest", nothing), None);
    let two = format!("{NEXTEST_BAD}\n{NEXTEST_OK}");
    assert_eq!(said(command, "nextest", &two), Some(false));
}

#[test]
fn a_result_per_part_counts_only_when_the_end_of_the_run_is_shown() {
    assert_eq!(
        said("cargo test 2>&1 | tail -4", "cargo test", CARGO_OK),
        Some(true)
    );
    let cut = format!("{CARGO_OK}\nerror: test failed, to rerun pass `-p a --lib`");
    assert_eq!(said("cargo test 2>&1 | tail -4", "cargo test", &cut), None);
    assert_eq!(
        said(
            "cargo test 2>&1 | grep 'test result: ok'",
            "cargo test",
            CARGO_OK
        ),
        None,
        "the filter may have dropped the part that failed"
    );
    assert_eq!(
        said("cargo test 2>/dev/null | tail -4", "cargo test", CARGO_OK),
        None,
        "the failure would have gone to the errors"
    );
    let failed = "test result: FAILED. 11 passed; 1 failed";
    assert_eq!(
        said("cargo test | grep result", "cargo test", failed),
        Some(false)
    );
}

#[test]
fn a_build_that_finished_passed_and_one_with_an_error_failed() {
    let command = "cargo clippy --all-targets -- -D warnings 2>&1 | tail -3";
    assert_eq!(said(command, "clippy", BUILT), Some(true));
    let broken = "error[E0425]: cannot find value `x`\nerror: could not compile `a`";
    assert_eq!(said(command, "clippy", broken), Some(false));
    assert_eq!(said(command, "clippy", "warning: unused"), None);
    assert_eq!(
        said("cargo test | tail -3", "cargo test", BUILT),
        None,
        "tests are built before they run"
    );
}

#[test]
fn a_line_that_something_else_may_have_printed_proves_nothing() {
    for command in [
        "cargo nextest run 2>&1 | tail -3; cat /tmp/old.log",
        "./verify.sh; cargo nextest run 2>&1 | tail -3",
        "cargo nextest run 2>&1 | tail -3; git show HEAD",
        "cargo nextest run -p a | tail -3; cargo nextest run -p b | tail -3",
    ] {
        assert_eq!(said(command, "nextest", NEXTEST_OK), None, "{command}");
    }
    let beside = "cargo clippy | tail -3; cargo nextest run 2>&1 | tail -3; git status --short";
    let both = format!("{BUILT}\n{NEXTEST_OK}\n M src/a.rs");
    assert_eq!(said(beside, "nextest", &both), Some(true));
    assert_eq!(
        said(beside, "clippy", &both),
        None,
        "nextest builds as well"
    );
}

#[test]
fn output_sent_to_a_file_counts_when_that_file_is_read_in_the_same_command() {
    let read = "cargo nextest run > /tmp/run.log 2>&1; tail -5 /tmp/run.log";
    assert_eq!(said(read, "nextest", NEXTEST_OK), Some(true));
    let other = "cargo nextest run > /tmp/run.log 2>&1; tail -5 /tmp/older.log";
    assert_eq!(said(other, "nextest", NEXTEST_OK), None);
    let unread = "cargo nextest run > /tmp/run.log 2>&1";
    assert_eq!(said(unread, "nextest", NEXTEST_OK), None);
    let some = "cargo test > /tmp/run.log 2>&1; grep 'result: ok' /tmp/run.log";
    assert_eq!(said(some, "cargo test", CARGO_OK), None);
}

#[test]
fn the_other_runners_are_read_by_their_own_summary() {
    let vitest = " Test Files  3 passed (3)\n      Tests  12 passed (12)\n   Duration  1.2s";
    assert_eq!(
        said("pnpm exec vitest run | tail -6", "vitest", vitest),
        Some(true)
    );
    assert_eq!(
        said("vitest run | grep Tests", "vitest", "Tests  12 passed (12)"),
        None
    );
    let unhandled = format!("{vitest}\n     Errors  1 error");
    assert_eq!(
        said("vitest run | tail -8", "vitest", &unhandled),
        Some(false)
    );
    let go = "ok  \texample.com/a\t0.2s\nok  \texample.com/b\t0.1s";
    assert_eq!(said("go test ./... | tail -3", "go test", go), Some(true));
    let go_failed = "--- FAIL: TestX\nFAIL\texample.com/a\t0.2s\nFAIL";
    assert_eq!(
        said("go test ./... | tail -3", "go test", go_failed),
        Some(false)
    );
    let svelte = "svelte-check found 0 errors and 2 warnings in 1 file";
    assert_eq!(
        said("pnpm exec svelte-check | tail -1", "svelte-check", svelte),
        Some(true)
    );
    assert_eq!(
        said("cargo nextest list | tail -1", "nextest", NEXTEST_OK),
        None
    );
}
