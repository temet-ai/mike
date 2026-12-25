use std::sync::LazyLock;

use regex::Regex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryStep {
    Push,
    PullRequest,
    Merge,
    Deploy,
    CloseIssue,
}

static FORBIDS: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\b(no|not|never|nobody|none|cannot)\b|n't\b").ok());
static PUSH: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\bpush(es|ed|ing)?\b").ok());
static PULL_REQUEST: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\b((pull|merge) requests?|prs?)\b").ok());
static MERGE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\bmerg(e|es|ed|ing)\b").ok());
static DEPLOY: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\bdeploy(s|ed|ing|ments?)?\b").ok());
static CLOSE_ISSUE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\bclos(e|es|ed|ing)\b[^.;\n]*\bissues?\b|\bissues?\b[^.;\n]*\bclosed?\b").ok()
});

impl DeliveryStep {
    pub const ALL: [Self; 5] = [
        Self::Push,
        Self::PullRequest,
        Self::Merge,
        Self::Deploy,
        Self::CloseIssue,
    ];

    fn words(self) -> Option<&'static Regex> {
        match self {
            Self::Push => PUSH.as_ref(),
            Self::PullRequest => PULL_REQUEST.as_ref(),
            Self::Merge => MERGE.as_ref(),
            Self::Deploy => DEPLOY.as_ref(),
            Self::CloseIssue => CLOSE_ISSUE.as_ref(),
        }
    }

    pub fn is_named_in(self, text: &str) -> bool {
        self.words()
            .is_some_and(|words| words.is_match(&without_file_names(text)))
    }
}

fn without_file_names(text: &str) -> String {
    text.split_whitespace()
        .filter(|word| {
            let name = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '.');
            !name.trim_end_matches('.').contains('.')
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn forbidden_by(rules: &[String]) -> Vec<DeliveryStep> {
    let forbidding: Vec<&str> = rules
        .iter()
        .flat_map(|rule| rule.split(['.', ';', '\n']))
        .filter_map(|sentence| {
            let word = FORBIDS.as_ref()?.find(sentence)?;
            Some(&sentence[word.end()..])
        })
        .collect();
    DeliveryStep::ALL
        .into_iter()
        .filter(|step| forbidding.iter().any(|rest| step.is_named_in(rest)))
        .collect()
}

#[cfg(test)]
#[path = "run_rules_tests.rs"]
mod tests;
