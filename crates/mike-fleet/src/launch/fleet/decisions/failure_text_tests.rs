use super::*;

#[test]
fn secrets_and_colours_are_taken_out_and_the_words_around_them_stay() {
    let sample = "abcd1234efgh";
    let shown = cleaned(&format!(
        "\u{1b}[31merror\u{1b}[0m: API_KEY={sample} refused for postgres://mike:hunter22@db/x with ghp_abcdefgh12345678"
    ));
    assert!(shown.starts_with("error: API_KEY="), "{shown}");
    for secret in [sample, "hunter22", "abcdefgh12345678"] {
        assert!(!shown.contains(secret), "{shown}");
    }
    assert!(shown.contains("@db/x"));
}

#[test]
fn a_failure_is_the_same_whatever_its_times_ids_and_scratch_folders_are() {
    let one = "error: lock /tmp/a1/x held since 2026-12-01T10:00:00Z by 4121";
    let two = "error: lock /tmp/zz/y held since 2026-12-03T11:20:09Z by 77";
    assert_eq!(signature(one), signature(two));
    assert_ne!(signature(one), signature("error: no space left on device"));
}

#[test]
fn a_test_run_is_signed_by_the_tests_that_failed() {
    let output = "   Compiling x\n        FAIL [   0.02s] (1/9) mike-fleet launch::a_stop_is_let_through\nerror: test run failed\n";
    let other = output.replace("0.02s", "9.10s").replace("(1/9)", "(8/9)");
    assert!(signature(output).contains("a_stop_is_let_through"));
    assert_eq!(signature(output), signature(&other));
}

#[test]
fn the_first_error_is_kept_when_only_the_end_would_fit() {
    let output = format!(
        "error: the first cause\n  --> src/a.rs:3:1\n{}done",
        "noise line\n".repeat(900)
    );
    let shown = focused(&output, 1_000);
    assert!(shown.contains("the first cause") && shown.ends_with("done"));
    assert!(shown.len() <= 1_010, "{}", shown.len());
    assert_eq!(focused("short", 1_000), "short");
}
