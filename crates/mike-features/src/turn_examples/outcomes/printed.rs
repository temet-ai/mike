use std::sync::LazyLock;

use regex::Regex;

use crate::dossier::turn_receipts::Call;
use crate::dossier::turn_receipts::effect::{May, effect, program_name};
use crate::dossier::turn_receipts::steps::{Join, steps};

const TOO_SHORT_TO_TELL_MS: f64 = 200.0;

const MAY_SHOW_AN_OLD_RUN: &[&str] = &[
    "awk",
    "cat",
    "curl",
    "docker",
    "echo",
    "find",
    "gh",
    "git",
    "glab",
    "grep",
    "head",
    "journalctl",
    "jq",
    "less",
    "printf",
    "rg",
    "sed",
    "ssh",
    "tail",
    "xargs",
];

fn pattern(text: &str) -> Regex {
    match Regex::new(text) {
        Ok(re) => re,
        Err(e) => panic!("invalid pattern for a printed run {text:?}: {e}"),
    }
}

static COLOURS: LazyLock<Regex> = LazyLock::new(|| pattern(r"\x1b\[[0-9;]*m"));
static SUMMARIES: LazyLock<[Regex; 4]> = LazyLock::new(|| {
    [
        pattern(
            r"(?m)^\s*test result: (?:ok|FAILED)\. \d+ passed; \d+ failed;.* finished in (\d+(?:\.\d+)?)(s)\s*$",
        ),
        pattern(r"(?m)^\s*Summary \[\s*(\d+(?:\.\d+)?)(s)\]\s+\d+(?:/\d+)? tests? run: "),
        pattern(r"(?m)^=+ (?:\d+ [a-z]+, )*\d+ (?:passed|failed)\b.* in (\d+(?:\.\d+)?)(s)\b.*=+$"),
        pattern(
            r"(?m)^\s*Test Files\s+\d+ (?:passed|failed)\b[^\n]*(?:\n[^\n]*){1,6}\n\s*Duration\s+(\d+(?:\.\d+)?)(ms|s)\b",
        ),
    ]
});

fn reported_ms(output: &str) -> Vec<f64> {
    let output = COLOURS.replace_all(output, "");
    SUMMARIES
        .iter()
        .flat_map(|summary| summary.captures_iter(&output))
        .filter_map(|found| {
            let amount: f64 = found[1].parse().ok()?;
            Some(if &found[2] == "ms" {
                amount
            } else {
                amount * 1_000.0
            })
        })
        .collect()
}

fn starts_something_unknown(command: &str) -> bool {
    let Some(steps) = steps(command) else {
        return false;
    };
    let starts = |at: usize| at == 0 || steps[at - 1].join != Some(Join::Pipe);
    let first: Vec<_> = steps
        .iter()
        .enumerate()
        .filter(|(at, _)| starts(*at))
        .map(|(_, step)| step)
        .collect();
    let may_be_old = first
        .iter()
        .any(|step| MAY_SHOW_AN_OLD_RUN.contains(&program_name(&step.words)));
    let in_background = steps.iter().any(|step| step.join == Some(Join::Background));
    !may_be_old && !in_background && first.iter().any(|step| effect(step).check == May::Unsure)
}

pub fn shows_a_run(call: &Call, took_ms: i64) -> bool {
    let (Some(command), Some(result)) = (&call.command, &call.result) else {
        return false;
    };
    let reported = reported_ms(&result.text);
    !reported.is_empty()
        && reported
            .iter()
            .all(|ms| (TOO_SHORT_TO_TELL_MS..=took_ms as f64).contains(ms))
        && starts_something_unknown(command)
}

#[cfg(test)]
#[path = "printed_tests.rs"]
mod tests;
