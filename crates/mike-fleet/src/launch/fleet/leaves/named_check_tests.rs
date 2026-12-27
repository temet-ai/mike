use super::*;

#[test]
fn a_check_that_is_a_command_names_itself() {
    assert_eq!(
        named_commands("sh slow_check.sh b.txt 480"),
        ["sh slow_check.sh b.txt 480"]
    );
    assert_eq!(
        named_commands("scripts/cx nextest run -p mike-lessons"),
        ["scripts/cx nextest run -p mike-lessons"]
    );
}

#[test]
fn a_check_in_prose_names_the_commands_it_quotes_and_no_other_span() {
    assert_eq!(
        named_commands("`make   test` passes and `b.txt` holds the word ready"),
        ["make test"]
    );
    assert!(named_commands("`src/parser.rs` holds the word ready").is_empty());
    assert!(named_commands("A test stores the word and finds both corrected.").is_empty());
    assert!(named_commands("test the page by hand, then look at it").is_empty());
}

#[test]
fn a_command_that_is_meant_to_fail_is_not_bound_to_exit_zero() {
    assert!(named_commands("`make test` fails without the fix").is_empty());
}

#[test]
fn a_command_that_hides_the_checks_exit_code_proves_nothing() {
    assert_eq!(runs("make  test", "make test"), Runs::Exactly);
    assert_eq!(runs("cd app && make test 2>&1", "make test"), Runs::Within);
    assert_eq!(runs("make test | tail -5", "make test"), Runs::Masked);
    assert_eq!(
        runs("set -o pipefail; make test | tail -5", "make test"),
        Runs::Within
    );
    assert_eq!(runs("make test; echo done", "make test"), Runs::Masked);
    assert_eq!(runs("make test && make push", "make test"), Runs::Masked);
    assert_eq!(runs("make tests", "make test"), Runs::No);
    assert_eq!(runs("make lint", "make test"), Runs::No);
}

#[test]
fn a_check_that_pipes_its_own_output_away_proves_nothing_and_a_quoted_bar_is_no_pipe() {
    let piped = "make test | tail -5";
    assert_eq!(runs(piped, piped), Runs::Masked);
    let quoted = "scripts/cx nextest run -E 'test(a) | test(b)'";
    assert_eq!(runs(quoted, quoted), Runs::Exactly);
}

#[test]
fn a_command_that_only_mentions_the_check_or_runs_a_part_of_it_imitates_it() {
    for ran in [
        "echo cargo test",
        "echo 'cargo test'",
        "false && cargo test",
        "true || cargo test",
        "! cargo test",
        "cargo test one_test",
        "cargo test --lib parser::tests::reads_commas",
        "cd app && cargo test one_test 2>&1",
        "timeout 600 cargo test -- --skip slow",
        "ONLY=one cargo test",
        "bash -c \"cargo test one_test\"",
        "cd $(false) && cargo test",
    ] {
        assert_eq!(runs(ran, "cargo test"), Runs::Imitated, "{ran}");
    }
}

#[test]
fn a_plain_wrapper_still_runs_the_whole_check() {
    assert_eq!(runs("cargo test 2>&1", "cargo test"), Runs::Exactly);
    for ran in [
        "cd app && cargo test",
        "set -euo pipefail; cd app && cargo test 2>&1",
        "timeout 600 cargo test",
        "cd app && timeout 10m cargo test 2>&1",
    ] {
        assert_eq!(runs(ran, "cargo test"), Runs::Within, "{ran}");
    }
}
