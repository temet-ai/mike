use super::shows_a_run;
use crate::turn_examples::tests::bash;

const CARGO: &str = "test result: ok. 35 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.31s";
const VITEST: &str = " Test Files  3 passed (3)\n      Tests  12 passed (12)\n   Start at  10:00:00\n   Duration  1.20s (transform 90ms)";

#[test]
fn a_summary_no_longer_than_the_call_shows_that_a_check_ran() {
    for output in [
        CARGO,
        VITEST,
        "     Summary [   1.500s] 120 tests run: 120 passed, 0 skipped",
        "===== 5 passed, 1 warning in 0.31s =====",
        "\u{1b}[32mtest result: ok. 1 passed; 0 failed; 0 ignored; finished in 0.90s\u{1b}[0m",
    ] {
        assert!(shows_a_run(&bash("./gate.sh", output), 3_000), "{output}");
    }
    assert!(shows_a_run(&bash("./gate.sh | tail -5", CARGO), 3_000));
}

#[test]
fn an_older_run_or_a_plain_reader_shows_nothing() {
    assert!(!shows_a_run(&bash("./gate.sh", CARGO), 400));
    assert!(!shows_a_run(&bash("./gate.sh", "all good"), 3_000));
    let too_short = CARGO.replace("2.31s", "0.01s");
    assert!(!shows_a_run(&bash("./gate.sh", &too_short), 3_000));
    for command in [
        "cat gate.log",
        "./list.sh && tail gate.log",
        "gh run view 5 --log",
        "./gate.sh &",
    ] {
        assert!(!shows_a_run(&bash(command, CARGO), 3_000), "{command}");
    }
}
