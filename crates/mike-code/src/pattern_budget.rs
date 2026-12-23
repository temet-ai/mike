use std::collections::BTreeMap;

use regex::{Error, RegexBuilder};
use serde::Deserialize;
use serde::de::IgnoredAny;

const SIZE_STEPS: [usize; 4] = [64 * 1024, 256 * 1024, 1024 * 1024, 4 * 1024 * 1024];
const TOTAL_BYTES: usize = 64 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(untagged)]
enum Node {
    Text(String),
    List(Vec<Node>),
    Map(BTreeMap<String, Node>),
    Other(IgnoredAny),
}

pub(crate) struct PatternBudget {
    left: usize,
}

impl PatternBudget {
    pub(crate) fn new() -> Self {
        Self { left: TOTAL_BYTES }
    }

    pub(crate) fn charge_file(&mut self, yaml: &str) -> Result<(), String> {
        let rules: Vec<Node> =
            serde_saphyr::from_multiple(yaml).map_err(|error| error.to_string())?;
        rules.iter().try_for_each(|rule| self.charge("", rule))
    }

    fn charge(&mut self, key: &str, node: &Node) -> Result<(), String> {
        match node {
            Node::Text(text) if is_pattern(key, text) => self.charge_pattern(text),
            Node::Text(_) | Node::Other(_) => Ok(()),
            Node::List(items) => items.iter().try_for_each(|item| self.charge(key, item)),
            Node::Map(fields) => fields
                .iter()
                .try_for_each(|(name, field)| self.charge(name, field)),
        }
    }

    fn charge_pattern(&mut self, pattern: &str) -> Result<(), String> {
        let size = SIZE_STEPS
            .into_iter()
            .find(|limit| fits(pattern, *limit))
            .ok_or_else(|| format!("the pattern {pattern:.60} is too large once compiled"))?;
        self.left = self.left.checked_sub(size).ok_or_else(|| {
            format!(
                "the patterns of all rule files together take more than {} MB once compiled",
                TOTAL_BYTES / (1024 * 1024)
            )
        })?;
        Ok(())
    }
}

fn is_pattern(key: &str, text: &str) -> bool {
    matches!(key, "regex" | "replace") || text.trim_start().starts_with("replace(")
}

fn fits(pattern: &str, limit: usize) -> bool {
    !matches!(
        RegexBuilder::new(pattern).size_limit(limit).build(),
        Err(Error::CompiledTooBig(_))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn charged(yaml: &str) -> Result<(), String> {
        PatternBudget::new().charge_file(yaml)
    }

    #[test]
    fn charge_file_pattern_too_large_once_compiled_is_refused_wherever_it_stands() {
        for rule in [
            "rule: {regex: '\\w{1,180}'}",
            "rule: {all: [{kind: a}, {not: {regex: '\\w{1,180}'}}]}",
            "id: a\n---\nconstraints: {A: {regex: '\\w{1,180}'}}",
            "transform: {B: {replace: {source: $A, replace: '\\w{1,180}', by: ''}}}",
            "transform: {B: \"replace($A, replace='\\\\w{1,180}', by='')\"}",
        ] {
            assert!(
                charged(rule).is_err_and(|reason| reason.contains("too large")),
                "{rule}"
            );
        }
        assert_eq!(
            charged("rule: {regex: '^\\w+$', pattern: 'a{1,180}'}"),
            Ok(())
        );
    }

    #[test]
    fn charge_file_many_patterns_that_fit_alone_are_refused_together() {
        let file = |count| format!("rule: {{any: [{}]}}", "{regex: '\\w{1,40}'},".repeat(count));
        assert_eq!(charged(&file(16)), Ok(()));
        assert!(charged(&file(17)).is_err_and(|reason| reason.contains("64 MB")));
    }
}
