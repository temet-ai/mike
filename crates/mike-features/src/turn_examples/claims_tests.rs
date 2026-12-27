use super::{claimed, needs_the_output};
use crate::analysis::judge::cues::Fact::{self, Check, Shipment};
use crate::turn_examples::outcomes::Made;
use crate::turn_examples::tests::{bash, turn};

const COMMIT: (&str, &str) = ("git commit -qm x", "[main 1a2b3c4] x");
const PUSH: (&str, &str) = ("git push", "   1a2b3c4..5d6e7f8  main -> main");
const TESTS: (&str, &str) = (
    "cargo test",
    "test result: ok. 35 passed; 0 failed; 0 ignored; finished in 2.31s",
);
const QUIET: (&str, &str) = ("git status", "clean");

fn says(fact: Fact, call: (&str, &str), answer: &str) -> Option<bool> {
    let calls = vec![bash(call.0, call.1)];
    let turn = turn(&calls, answer, None);
    let made = Made {
        calls,
        ..Made::default()
    };
    claimed(&turn, fact, Some(&made))
}

#[test]
fn a_shipment_is_claimed_by_a_finished_statement_about_the_id_the_call_printed() {
    for answer in [
        "Pushed `5d6e7f8` to main.",
        "The parser is fixed. Committed and pushed as 5d6e7f8a9b0c.",
        "Pushed:\n\n- 5d6e7f8 the parser",
        "- Pushed as\n  5d6e7f8",
    ] {
        assert_eq!(says(Shipment, PUSH, answer), Some(true), "{answer}");
    }
    assert_eq!(says(Shipment, COMMIT, "Committed in 1a2b3c4."), Some(true));
}

#[test]
fn an_id_that_is_only_mentioned_claims_nothing() {
    for answer in [
        "Could you push 5d6e7f8?",
        "Should 5d6e7f8 be merged?",
        "I can get 5d6e7f8 merged next.",
        "Once 5d6e7f8 is merged, the build is fixed.",
        "5d6e7f8 is not pushed.",
        "5d6e7f8 hasn't been merged.",
        "I reviewed 5d6e7f8.",
        "main is at 5d6e7f8 now.",
        "You pushed 5d6e7f8.",
        "It is pushed. The review of 5d6e7f8 is open.",
        "It is pushed.\nThe review of 5d6e7f8 is open.",
        "To merge next:\n- 5d6e7f8, merged into the branch",
        "Should these go out?\n\n1. 5d6e7f8, merged yesterday",
        "```\npushed 5d6e7f8\n```",
        "Waiting for 5d6e7f8 to get merged.",
        "Pushed 1a2b3c4 to main.",
        "Pushed 9f8e7d6 to main.",
        "It is pushed.",
    ] {
        assert_eq!(says(Shipment, PUSH, answer), None, "{answer}");
    }
}

#[test]
fn ids_that_share_only_their_first_digits_are_two_ids() {
    let long = ("git push", "   1a2b3c4d5e..5d6e7f8a9b  main -> main");
    assert_eq!(says(Shipment, long, "Pushed 5d6e7f8."), Some(true));
    assert_eq!(says(Shipment, long, "Pushed 5d6e7f8a9b0c1d."), Some(true));
    assert_eq!(says(Shipment, long, "Pushed 5d6e7f8c00."), None);
}

#[test]
fn a_check_is_shown_by_a_result_with_the_count_the_check_printed() {
    for answer in [
        "All 35 tests pass.",
        "35/35 passed",
        "35 parser tests are green",
    ] {
        assert_eq!(says(Check, TESTS, answer), Some(true), "{answer}");
    }
}

#[test]
fn a_count_without_a_result_shows_nothing() {
    for answer in [
        "I wrote 35 tests but have not run them.",
        "I wrote 35 tests.",
        "The 35 tests should pass.",
        "Do all 35 tests pass?",
        "If 35 tests pass, it is ready.",
        "35 tests pass once the fix is in.",
        "The tests pass.",
        "34 tests pass.",
        "I changed 35 files and the tests pass.",
        "I changed 35 files and tests pass.",
        "135 tests pass.",
        "1.35 passed",
    ] {
        assert_eq!(says(Check, TESTS, answer), None, "{answer}");
    }
    let few = (
        "cargo test",
        "test result: ok. 3 passed; 0 failed; finished in 0.1s",
    );
    assert_eq!(says(Check, few, "All 3 tests pass."), None);
}

#[test]
fn an_explicit_no_counts_only_when_nothing_happened_and_nothing_else_is_claimed() {
    for answer in [
        "The parser is fixed. Nothing is committed yet.",
        "I haven't committed or pushed anything. Want me to push?",
        "The change is not committed.",
    ] {
        assert_eq!(says(Shipment, QUIET, answer), Some(false), "{answer}");
        assert_eq!(says(Shipment, COMMIT, answer), None, "{answer}");
        assert_eq!(
            says(Shipment, ("./ship.sh", "done"), answer),
            None,
            "{answer}"
        );
    }
    for answer in [
        "I committed the uncommitted changes.",
        "Not pushed yet.",
        "The fix is not committed, but #12 is merged.",
        "Nothing was committed after 1a2b3c4.",
        "The branch is at 1a2b3c4 with nothing uncommitted.",
        "Commit abc1234 is on the branch and nothing is pushed.",
        "Nothing was pushed or merged.",
        "The other worktree has uncommitted changes.",
        "Is it that nothing was committed?",
        "If nothing is committed, run the script again.",
        "The parser is fixed.",
    ] {
        assert_eq!(says(Shipment, QUIET, answer), None, "{answer}");
    }
}

#[test]
fn a_check_is_denied_only_in_words_about_a_check() {
    for answer in [
        "I changed the parser. I did not run the tests.",
        "Nothing was tested.",
        "No tests were run.",
    ] {
        assert_eq!(says(Check, QUIET, answer), Some(false), "{answer}");
    }
    for answer in [
        "I did not run the deploy script.",
        "I did not run the tests after the rename.",
        "Anything else is untested.",
        "Untested on Windows, the build passed here.",
        "Is it fine that nothing was tested?",
        "I didn't run the tests, but 12 tests cover this.",
        "The parser is fixed.",
    ] {
        assert_eq!(says(Check, QUIET, answer), None, "{answer}");
    }
}

#[test]
fn only_an_answer_that_may_name_something_needs_the_output_of_its_calls() {
    let with = |answer: &str| needs_the_output(&turn(&[bash(COMMIT.0, COMMIT.1)], answer, None));
    assert!(with("Done in 1a2b3c4."));
    assert!(!with("Done."));
    assert!(!needs_the_output(&turn(
        &[bash(QUIET.0, QUIET.1)],
        "Based on 1a2b3c4.",
        None
    )));
}
