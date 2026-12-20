use serde_json::{Map, Value, json};

use super::compose::Status;
use super::facts::ends_with_operator_question;
use super::questions::key;
use crate::llm::decisions::text::{head_chars, tail_chars};
use crate::store::persistence::acceptance_criteria::AcceptanceCriteriaMap;

pub const MAX_CRITERIA: usize = 15;
pub const BRIEF_CHARS: usize = 400;
const BRIEF_HEAD: usize = 260;
const BRIEF_TAIL: usize = 130;
const BRIEF_CUT: &str = " [...] ";
const DIGEST_CHARS: usize = 8_000;
const TURN_END_CHARS: usize = 1_200;
const RULE_OPENINGS: &[&str] = &[
    "no ",
    "nothing ",
    "never ",
    "do not ",
    "don't ",
    "don\u{2019}t ",
    "without ",
];
const EVERY_TURN_OPENINGS: &[&str] = &["every ", "each ", "always "];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Criterion {
    pub text: String,
    pub inferred: bool,
    pub context: Option<String>,
    pub so_far: Option<SoFar>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoFar {
    pub status: Option<Status>,
    pub turn_id: Option<i64>,
    pub opened_again: Option<&'static str>,
}

impl Criterion {
    pub fn is_rule(&self) -> bool {
        is_rule(&self.text)
    }
}

pub fn is_rule(text: &str) -> bool {
    let lower = text.trim_start().to_lowercase();
    RULE_OPENINGS
        .iter()
        .any(|opening| lower.starts_with(opening))
}

pub fn stands_every_turn(text: &str) -> bool {
    let lower = text.trim_start().to_lowercase();
    EVERY_TURN_OPENINGS
        .iter()
        .any(|opening| lower.starts_with(opening))
}

pub fn brief(text: &str) -> String {
    if text.chars().count() <= BRIEF_CHARS {
        return text.to_owned();
    }
    format!(
        "{}{BRIEF_CUT}{}",
        head_chars(text, BRIEF_HEAD),
        tail_chars(text, BRIEF_TAIL)
    )
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Part {
    Earlier,
    #[default]
    Last,
}

pub struct Evidence<'a> {
    pub part: Part,
    pub trajectory: &'a str,
    pub turn_end: &'a str,
    pub earlier_turns: &'a [String],
}

fn strip_marker(line: &str) -> &str {
    let line = line.trim();
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(marker) {
            return rest.trim_start();
        }
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    match line[digits..].strip_prefix(". ") {
        Some(rest) if digits > 0 => rest.trim_start(),
        _ => line,
    }
}

fn parse_line(line: &str) -> Option<Criterion> {
    let text = strip_marker(line);
    let (inferred, text) = match text.strip_prefix("[inferred") {
        Some(rest) => (true, rest.split_once(']').map_or(rest, |(_, after)| after)),
        None => (false, text),
    };
    let text = text.trim();
    let text = text.strip_prefix("[operator asked]").unwrap_or(text).trim();
    (!text.is_empty()).then(|| Criterion {
        text: text.to_owned(),
        inferred,
        context: None,
        so_far: None,
    })
}

fn has_marker(line: &str) -> bool {
    strip_marker(line).len() != line.trim().len()
}

fn their_words(line: &str) -> Option<&str> {
    let rest = line.trim().strip_prefix("(their words:")?.trim();
    let rest = rest.strip_suffix(')').unwrap_or(rest).trim();
    Some(rest.trim_matches(['"', '\u{201c}', '\u{201d}']).trim())
}

fn is_heading(line: &str) -> bool {
    let text = line.trim();
    text.ends_with(':') || text.to_lowercase().starts_with("acceptance criteria")
}

fn continues_criterion(line: &str) -> bool {
    line.starts_with([' ', '\t'])
}

fn absorb(found: &mut Vec<Criterion>, line: &str, listed: bool) {
    if let Some(words) = their_words(line) {
        if let Some(last) = found.last_mut() {
            last.context = (!words.is_empty()).then(|| words.to_owned());
        }
        return;
    }
    if line.trim().is_empty() || is_heading(line) {
        return;
    }
    if !listed || has_marker(line) {
        found.extend(parse_line(line));
        return;
    }
    if let Some(last) = found.last_mut().filter(|_| continues_criterion(line)) {
        last.text.push(' ');
        last.text.push_str(line.trim());
    }
}

pub fn thread_criteria(block: &str) -> Vec<Criterion> {
    let listed = block.lines().any(has_marker);
    let mut found = Vec::new();
    for line in block.lines() {
        absorb(&mut found, line, listed);
    }
    found.truncate(MAX_CRITERIA);
    found
}

pub fn intake_criteria(map: &AcceptanceCriteriaMap) -> Vec<Criterion> {
    map.criteria
        .iter()
        .filter(|row| !row.criterion.trim().is_empty() && !is_heading(&row.criterion))
        .map(|row| Criterion {
            text: row.criterion.trim().to_owned(),
            inferred: row.provenance != "operator",
            context: row
                .operator_span
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            so_far: None,
        })
        .take(MAX_CRITERIA)
        .collect()
}

fn so_far_value(so_far: &SoFar) -> Value {
    let mut value = json!({ "status": so_far.status.map_or("not judged yet", Status::as_str) });
    if let Some(turn) = so_far.turn_id {
        value["turn"] = json!(turn);
    }
    if let Some(reason) = so_far.opened_again {
        value["opened_again"] = json!(reason);
    }
    value
}

fn criterion_value(criterion: &Criterion) -> Value {
    let kind = if criterion.is_rule() {
        "rule"
    } else {
        "outcome"
    };
    let mut value = json!({ "text": brief(&criterion.text), "kind": kind });
    if let Some(words) = &criterion.context {
        value["their_words"] = Value::String(brief(words));
    }
    if let Some(so_far) = &criterion.so_far {
        value["so_far"] = so_far_value(so_far);
    }
    value
}

pub fn tail_lines(text: &str, max: usize) -> String {
    let mut used = 0;
    let kept: Vec<&str> = text
        .lines()
        .rev()
        .take_while(|line| {
            used += line.chars().count() + 1;
            used <= max + 1
        })
        .collect();
    if kept.is_empty() {
        return tail_chars(text, max).to_owned();
    }
    kept.into_iter().rev().collect::<Vec<_>>().join("\n")
}

pub fn state(criteria: &[Criterion], evidence: &Evidence<'_>) -> Value {
    let by_key: Map<String, Value> = criteria
        .iter()
        .enumerate()
        .map(|(i, c)| (key(i), criterion_value(c)))
        .collect();
    let trajectory = tail_lines(evidence.trajectory.trim_end(), DIGEST_CHARS);
    if evidence.part == Part::Earlier {
        return json!({ "criteria": by_key, "evidence": { "trajectory": trajectory } });
    }
    json!({
        "criteria": by_key,
        "evidence": {
            "trajectory": trajectory,
            "turn_end": tail_chars(evidence.turn_end.trim_end(), TURN_END_CHARS),
        },
        "facts": {
            "ends_with_operator_question": ends_with_operator_question(evidence.turn_end),
            "earlier_turns": evidence.earlier_turns,
        },
    })
}
