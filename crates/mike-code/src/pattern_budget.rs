use std::fmt;

use regex::{Error, RegexBuilder};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

const SMALLEST_STEP: u32 = 12;
const LARGEST_STEP: u32 = 22;
const TOTAL_BYTES: usize = 64 * 1024 * 1024;

pub(crate) struct PatternBudget {
    left: usize,
}

impl PatternBudget {
    pub(crate) fn new() -> Self {
        Self { left: TOTAL_BYTES }
    }

    pub(crate) fn charge_file(&mut self, yaml: &str) -> Result<(), String> {
        let rules: Vec<Node> =
            ast_grep_config::from_multiple(yaml).map_err(|error| error.to_string())?;
        rules
            .iter()
            .flat_map(|rule| &rule.patterns)
            .try_for_each(|pattern| self.charge(pattern))
    }

    fn charge(&mut self, pattern: &str) -> Result<(), String> {
        let size = room_for(pattern)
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

fn room_for(pattern: &str) -> Option<usize> {
    for size in (SMALLEST_STEP..=LARGEST_STEP).map(|step| 1_usize << step) {
        match RegexBuilder::new(pattern).size_limit(size).build() {
            Ok(regex) => return Some(size.saturating_mul(regex.captures_len())),
            Err(Error::CompiledTooBig(_)) => {}
            Err(_) => return Some(size),
        }
    }
    None
}

fn shorthand_pattern(text: &str) -> Option<String> {
    let (function, rest) = text.trim().split_once('(')?;
    if function.trim() != "replace" {
        return None;
    }
    let (_, arguments) = rest.trim_end_matches(')').split_once(',')?;
    let mut rest = arguments.trim();
    let mut pattern = None;
    while let Some((name, value)) = rest.split_once('=') {
        let value = value.trim_start();
        let end = match value.chars().next()? {
            '[' => value.find(']')? + 1,
            quote @ ('\'' | '"') => value[1..].find(quote)? + 2,
            _ => value.find(',').unwrap_or(value.len()),
        };
        if name.trim() == "replace" {
            pattern = ast_grep_config::from_str(&value[..end]).ok();
        }
        rest = value[end..].trim_start().trim_start_matches(',').trim();
    }
    pattern
}

#[derive(Default)]
struct Node {
    text: Option<String>,
    patterns: Vec<String>,
}

impl Node {
    fn take(&mut self, value: Node, text_is_pattern: bool) {
        self.patterns.extend(value.patterns);
        if text_is_pattern {
            self.patterns.extend(value.text);
        }
    }
}

fn may_name_a_pattern(key: &Node) -> bool {
    key.text
        .as_deref()
        .is_none_or(|name| matches!(name, "regex" | "replace"))
}

struct NodeVisitor;

impl<'de> Visitor<'de> for NodeVisitor {
    type Value = Node;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any value")
    }

    fn visit_bool<E>(self, _: bool) -> Result<Node, E> {
        Ok(Node::default())
    }

    fn visit_i64<E>(self, _: i64) -> Result<Node, E> {
        Ok(Node::default())
    }

    fn visit_u64<E>(self, _: u64) -> Result<Node, E> {
        Ok(Node::default())
    }

    fn visit_f64<E>(self, _: f64) -> Result<Node, E> {
        Ok(Node::default())
    }

    fn visit_unit<E>(self) -> Result<Node, E> {
        Ok(Node::default())
    }

    fn visit_str<E>(self, text: &str) -> Result<Node, E> {
        Ok(Node {
            patterns: shorthand_pattern(text).into_iter().collect(),
            text: Some(text.to_owned()),
        })
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Node, A::Error> {
        let mut found = Node::default();
        while let Some(item) = items.next_element::<Node>()? {
            found.take(item, true);
        }
        Ok(found)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Node, A::Error> {
        let mut found = Node::default();
        while let Some((key, value)) = fields.next_entry::<Node, Node>()? {
            found.take(value, may_name_a_pattern(&key));
        }
        Ok(found)
    }
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(NodeVisitor)
    }
}

#[cfg(test)]
#[path = "pattern_budget_tests.rs"]
mod tests;
