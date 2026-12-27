use super::tests::{answers, input};
use super::*;
use crate::llm::decisions::Answer;

#[test]
fn compose_a_command_that_imitates_the_named_check_never_passes() {
    let judged = |ran: &str| {
        let mut input = input(Some(0), &[]);
        input.criteria[0].check = "`cargo test`".to_owned();
        input.report.exercised_command = ran.to_owned();
        let mut asked = answers(0.95, 0.95);
        let sure = Answer::Noul {
            noul: 0.99,
            confidence: None,
        };
        asked.answers.insert(runs_check_key(1), sure);
        compose(&asked, &input)
    };
    for ran in [
        "echo cargo test",
        "false && cargo test",
        "cargo test one_test",
        "cargo test parser::tests::reads_commas",
    ] {
        assert_eq!(judged(ran), Composed::Check, "{ran}");
    }
    for ran in ["cargo test", "cd app && cargo test 2>&1"] {
        assert_eq!(judged(ran), Composed::Pass { weakest: 0.95 }, "{ran}");
    }
}

#[test]
fn an_imitation_is_no_run_of_the_named_check() {
    let mut input = input(Some(0), &[]);
    input.criteria[0].check = "`cargo test`".to_owned();
    for (ran, is_run) in [
        ("cargo test", true),
        ("echo cargo test", false),
        ("cargo test one_test", false),
    ] {
        input.report.exercised_command = ran.to_owned();
        assert_eq!(
            runs_the_named_check(&input.criteria[0], &input.report),
            is_run,
            "{ran}"
        );
    }
}
