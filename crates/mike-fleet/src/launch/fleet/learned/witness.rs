use std::collections::BTreeSet;

use crate::launch::fleet::leaves::named_check::{Runs, named_commands, runs};

const SAYS_ONLY_THAT_IT_PASSES: [&str; 20] = [
    "0", "all", "and", "are", "both", "code", "command", "commands", "exit", "exits", "green",
    "is", "pass", "passes", "run", "runs", "succeeds", "the", "with", "zero",
];

pub fn ran_exactly(ran: &str, named: &str) -> bool {
    runs(ran, named) == Runs::Exactly
}

pub fn commands_alone(check: &str) -> Vec<String> {
    let commands = named_commands(check);
    if !check.contains('`') {
        return commands;
    }
    let spans = check.split('`').skip(1).step_by(2).count();
    let prose: String = check.split('`').step_by(2).collect::<Vec<_>>().join(" ");
    let prose = prose.to_lowercase();
    let left: BTreeSet<&str> = prose
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty() && !SAYS_ONLY_THAT_IT_PASSES.contains(word))
        .collect();
    if spans == commands.len() && left.is_empty() {
        commands
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_command_itself_witnesses_a_named_command() {
        assert!(ran_exactly("cargo test", "cargo test"));
        assert!(ran_exactly("cargo  test 2>&1", "cargo test"));
        for ran in [
            "echo cargo test",
            "false && cargo test",
            "cd elsewhere && cargo test",
            "cargo test one_test",
            "cargo test || true",
            "cargo test | tail -5",
        ] {
            assert!(!ran_exactly(ran, "cargo test"), "{ran}");
        }
    }

    #[test]
    fn a_check_that_asks_for_more_than_its_commands_is_not_decided_by_them() {
        assert_eq!(commands_alone("make build"), ["make build"]);
        let both = "`make build` and `make lint` pass.";
        assert_eq!(commands_alone(both), ["make build", "make lint"]);
        for check in [
            "`make build` passes and the page lists every seat",
            "`make build` passes, `Seats` is shown",
            "A person reads it.",
            "`make build` fails on a missing file",
        ] {
            assert!(commands_alone(check).is_empty(), "{check}");
        }
    }
}
