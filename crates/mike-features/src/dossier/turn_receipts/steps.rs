use std::sync::LazyLock;

use regex::Regex;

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
}

static HEREDOC: LazyLock<Regex> = LazyLock::new(|| {
    match Regex::new(r#"(?:^|[^<])<<-?\s*(?:'([A-Za-z_]\w*)'|"([A-Za-z_]\w*)"|\\?([A-Za-z_]\w*))"#)
    {
        Ok(re) => re,
        Err(e) => panic!("invalid heredoc pattern: {e}"),
    }
});

const TESTS_A_COMMAND: [&str; 5] = ["!", "if", "elif", "while", "until"];

const WRAPPERS: [&str; 16] = [
    "sudo", "time", "nohup", "env", "command", "exec", "if", "then", "else", "elif", "do", "while",
    "until", "!", "{", "}",
];

fn heredoc_ends(line: &str) -> Vec<String> {
    HEREDOC
        .captures_iter(line)
        .filter_map(|found| {
            [1, 2, 3]
                .iter()
                .find_map(|group| found.get(*group))
                .map(|name| name.as_str().to_owned())
        })
        .collect()
}

fn without_heredocs(command: &str) -> Option<String> {
    let mut kept = String::with_capacity(command.len());
    let mut open: Vec<String> = Vec::new();
    for line in command.lines() {
        match open.first() {
            Some(end) if line.trim() == end => {
                open.remove(0);
            }
            Some(_) => {}
            None => {
                open = heredoc_ends(line);
                kept.push_str(&HEREDOC.replace_all(line, " "));
                kept.push('\n');
            }
        }
    }
    open.is_empty().then_some(kept)
}

fn without_quotes(command: &str) -> Option<String> {
    let mut kept = String::with_capacity(command.len());
    let mut open: Option<char> = None;
    let mut chars = command.chars();
    while let Some(ch) = chars.next() {
        match open {
            Some('"') if ch == '\\' => {
                chars.next();
            }
            Some(quote) if ch == quote => open = None,
            Some(_) => {}
            None if ch == '\'' || ch == '"' => {
                kept.push('_');
                open = Some(ch);
            }
            None if ch == '\\' => {
                if chars.next() != Some('\n') {
                    kept.push('_');
                }
            }
            None => kept.push(ch),
        }
    }
    open.is_none().then_some(kept)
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
    let code = text.split(" #").next().unwrap_or_default();
    if code.trim_start().starts_with('#') {
        return Vec::new();
    }
    code.trim_end_matches('$')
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
    let bare = without_quotes(&without_heredocs(command)?)?;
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
        push(&mut steps, &bare[start..at], (Some(join), &nesting));
        nesting.passes(bare[at..].chars().next(), before);
        at += width;
        start = at;
    }
    push(&mut steps, &bare[start..], (None, &nesting));
    if let Some(last) = steps.last_mut()
        && last.join != Some(Join::Background)
    {
        last.join = None;
    }
    Some(steps)
}

fn push(steps: &mut Vec<Step>, text: &str, (join, nesting): (Option<Join>, &Nesting)) {
    let written = words_of(text);
    let is_tested = written
        .iter()
        .take_while(|word| WRAPPERS.contains(&word.as_str()))
        .any(|word| TESTS_A_COMMAND.contains(&word.as_str()));
    let words = unwrapped(written);
    if !words.is_empty() {
        steps.push(Step {
            words,
            join,
            is_tested,
            is_substituted: nesting.is_substituted(),
            is_in_a_subshell: !nesting.open.is_empty(),
        });
    }
}

#[cfg(test)]
#[path = "steps_tests.rs"]
mod tests;
