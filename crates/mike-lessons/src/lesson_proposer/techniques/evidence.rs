use std::fmt::Write as _;
use std::sync::LazyLock;

use regex::Regex;

use super::private_text::{holds_a_private_key, opens_a_credential_store, scrub};
use crate::store::persistence::lessons::proposals::worked_examples::CapturedStep;

const INPUT_CHARS: usize = 1_500;
const OUTPUT_CHARS: usize = 2_000;
const SAID_CHARS: usize = 1_500;
const CUT: &str = "\n[...]\n";

static REPORTS_A_FAILURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)\b[1-9]\d* (?:tests? )?failed\b|test result: FAILED|^--- FAIL|^# fail [1-9]")
        .unwrap_or_else(|error| unreachable!("fixed pattern: {error}"))
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub tool: String,
    pub input: String,
    pub output: String,
    pub failed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    pub asked: String,
    pub ended: String,
    pub steps: Vec<Step>,
}

fn clip(text: &str, limit: usize) -> String {
    let chars = text.chars().count();
    if chars <= limit {
        return text.to_owned();
    }
    let head = limit / 3;
    let tail = limit - head;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(chars - tail).collect();
    format!("{start}{CUT}{end}")
}

fn readable(text: &str, limit: usize) -> String {
    clip(&scrub(text), limit)
}

fn shown(step: &CapturedStep) -> Option<Step> {
    if opens_a_credential_store(&step.input)
        || holds_a_private_key(&step.input)
        || holds_a_private_key(&step.output)
    {
        return None;
    }
    Some(Step {
        tool: scrub(&step.tool),
        input: readable(&step.input, INPUT_CHARS),
        output: readable(&step.output, OUTPUT_CHARS),
        failed: step.failed || REPORTS_A_FAILURE.is_match(&step.output),
    })
}

impl Evidence {
    pub fn new(asked: Option<&str>, ended: Option<&str>, captured: &[CapturedStep]) -> Self {
        Self {
            asked: readable(asked.unwrap_or_default(), SAID_CHARS),
            ended: readable(ended.unwrap_or_default(), SAID_CHARS),
            steps: captured.iter().filter_map(shown).collect(),
        }
    }

    pub fn render(&self, max_chars: usize) -> String {
        let mut out = format!(
            "## CHARACTER LIMIT FOR THE FOUR FIELDS TOGETHER\n{max_chars}\n\n\
             ## WHAT THE SESSION WAS ASKED\n{}\n\n## HOW IT ENDED ITS TURN\n{}\n\n## TOOL CALLS\n",
            self.asked, self.ended
        );
        for (index, step) in self.steps.iter().enumerate() {
            let outcome = if step.failed { "error" } else { "result" };
            let _ = writeln!(
                out,
                "### S{} {}\n<<<\n{}\n>>>\n{outcome}:\n<<<\n{}\n>>>\n",
                index + 1,
                step.tool,
                step.input,
                step.output
            );
        }
        out
    }
}

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;
