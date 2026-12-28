use super::documents::{starts_a_comment, without_documents};
use super::within::{Held, without_marks};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Join {
    And,
    Or,
    Pipe,
    Then,
    Background,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    pub words: Vec<String>,
    pub join: Option<Join>,
    pub is_tested: bool,
    pub is_substituted: bool,
    pub is_in_a_subshell: bool,
    pub within: Vec<Step>,
}

impl Step {
    pub fn all_within(&self) -> Vec<&Self> {
        self.within
            .iter()
            .flat_map(|inner| std::iter::once(inner).chain(inner.all_within()))
            .collect()
    }
}

const TESTS_A_COMMAND: [&str; 5] = ["!", "if", "elif", "while", "until"];

const WRAPPERS: [&str; 16] = [
    "sudo", "time", "nohup", "env", "command", "exec", "if", "then", "else", "elif", "do", "while",
    "until", "!", "{", "}",
];

fn shown_of(quoted: &[char]) -> String {
    let is_an_option = quoted.first() == Some(&'-');
    let name = quoted
        .iter()
        .take_while(|ch| is_an_option && (**ch == '-' || ch.is_ascii_alphanumeric()));
    name.chain(&['_']).collect()
}

fn without_quotes(command: &str, held: &mut Held) -> Option<String> {
    let text: Vec<char> = command.chars().collect();
    let mut kept = String::with_capacity(command.len());
    let mut at = 0;
    while let Some(&ch) = text.get(at) {
        let before = at.checked_sub(1).map(|before| text[before]);
        at = match ch {
            _ if starts_a_comment(ch, before) => {
                let ends = text[at..].iter().position(|ch| *ch == '\n');
                ends.map_or(text.len(), |ends| at + ends)
            }
            '\'' => {
                let closes = at + 1 + text[at + 1..].iter().position(|ch| *ch == '\'')?;
                kept.push_str(&shown_of(&text[at + 1..closes]));
                closes + 1
            }
            '"' => {
                let (mark, closes) = held.keep_from_quotes(&text, at + 1)?;
                kept.push_str(&shown_of(&text[at + 1..closes]));
                kept.extend(mark);
                closes + 1
            }
            '\\' => {
                if text.get(at + 1) != Some(&'\n') {
                    kept.push('_');
                }
                at + 2
            }
            _ => {
                kept.push(ch);
                at + 1
            }
        };
    }
    Some(kept)
}

fn joins_at(rest: &str, before: Option<char>) -> Option<(Join, usize)> {
    let next = rest.chars().nth(1);
    match rest.chars().next()? {
        '&' if next == Some('&') => Some((Join::And, 2)),
        '|' if next == Some('|') => Some((Join::Or, 2)),
        '|' if next == Some('&') => Some((Join::Pipe, 2)),
        '|' => Some((Join::Pipe, 1)),
        '&' if before == Some('>') || next == Some('>') => None,
        '&' => Some((Join::Background, 1)),
        ';' | '\n' | '(' | ')' | '`' => Some((Join::Then, 1)),
        _ => None,
    }
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn is_timeout_argument(word: &str) -> bool {
    word.starts_with(|c: char| c == '-' || c.is_ascii_digit())
}

fn unwrapped(words: Vec<String>) -> Vec<String> {
    let mut rest = words.as_slice();
    while let Some(first) = rest.first() {
        if first == "timeout" {
            rest = &rest[1..];
            while rest.first().is_some_and(|word| is_timeout_argument(word)) {
                rest = &rest[1..];
            }
        } else if is_assignment(first) || WRAPPERS.contains(&first.as_str()) {
            rest = &rest[1..];
        } else {
            break;
        }
    }
    rest.to_vec()
}

fn words_of(text: &str) -> Vec<String> {
    without_marks(text, "")
        .trim_end_matches('$')
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

#[derive(Default)]
struct Nesting {
    open: Vec<bool>,
    a_function_may_hold_the_rest: bool,
}

impl Nesting {
    fn is_substituted(&self) -> bool {
        self.a_function_may_hold_the_rest || self.open.contains(&true)
    }

    fn passes(&mut self, ch: Option<char>, before: Option<char>) {
        match ch {
            Some('(') => {
                let is_read = matches!(before, Some('$' | '<' | '>'));
                self.open.push(is_read);
            }
            Some(')') => {
                self.a_function_may_hold_the_rest |= before == Some('(');
                self.open.pop();
            }
            Some('`') if self.open.last() == Some(&true) => {
                self.open.pop();
            }
            Some('`') => self.open.push(true),
            _ => {}
        }
    }
}

pub fn steps(command: &str) -> Option<Vec<Step>> {
    let mut held = Held::default();
    let command = without_documents(&without_marks(command, "_"), &mut held)?;
    split(&command, &mut held)
}

fn split(command: &str, held: &mut Held) -> Option<Vec<Step>> {
    let bare = without_quotes(command, held)?;
    let mut steps: Vec<Step> = Vec::new();
    let mut nesting = Nesting::default();
    let mut start = 0;
    let mut at = 0;
    while at < bare.len() {
        let before = bare[..at].chars().next_back();
        let Some((join, width)) = joins_at(&bare[at..], before) else {
            at += bare[at..].chars().next().map_or(1, char::len_utf8);
            continue;
        };
        push(&mut steps, &bare[start..at], (Some(join), &nesting), held);
        nesting.passes(bare[at..].chars().next(), before);
        at += width;
        start = at;
    }
    push(&mut steps, &bare[start..], (None, &nesting), held);
    if let Some(last) = steps.last_mut()
        && last.join != Some(Join::Background)
    {
        last.join = None;
    }
    Some(steps)
}

fn push(
    steps: &mut Vec<Step>,
    text: &str,
    (join, nesting): (Option<Join>, &Nesting),
    held: &mut Held,
) {
    let within = held.run_within(text, split);
    let written = words_of(text);
    let is_tested = written
        .iter()
        .take_while(|word| WRAPPERS.contains(&word.as_str()))
        .any(|word| TESTS_A_COMMAND.contains(&word.as_str()));
    let words = unwrapped(written);
    if !words.is_empty() || !within.is_empty() {
        steps.push(Step {
            words,
            join,
            is_tested,
            is_substituted: nesting.is_substituted(),
            is_in_a_subshell: !nesting.open.is_empty(),
            within,
        });
    }
}

#[cfg(test)]
#[path = "steps_tests.rs"]
mod tests;
