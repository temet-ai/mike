use std::collections::VecDeque;
use std::ops::Range;
use std::str::Chars;
use std::sync::OnceLock;

use regex::Regex;

const WRAPPERS: &[&str] = &[
    "env", "command", "exec", "nohup", "time", "builtin", "sudo", "nice",
];
const LEADING_KEYWORDS: &[&str] = &[
    "do", "then", "else", "elif", "{", "!", "if", "while", "until",
];
const SHELLS: &[&str] = &["bash", "sh", "zsh"];

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        name.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

pub fn past_prefixes(words: &[String]) -> &[String] {
    let mut rest = words;
    loop {
        match rest.split_first() {
            Some((word, tail)) if is_assignment(word) || WRAPPERS.contains(&word.as_str()) => {
                rest = tail;
            }
            Some((word, tail)) if word == "timeout" => rest = past_timeout(tail),
            _ => return rest,
        }
    }
}

fn past_timeout(args: &[String]) -> &[String] {
    let mut rest = args;
    while let Some((word, tail)) = rest.split_first() {
        rest = match word.as_str() {
            "-k" | "-s" | "--kill-after" | "--signal" => tail.get(1..).unwrap_or_default(),
            option if option.starts_with('-') => tail,
            _ => return tail,
        };
    }
    rest
}

fn heredoc_start() -> Option<&'static Regex> {
    static PATTERN: OnceLock<Option<Regex>> = OnceLock::new();
    PATTERN
        .get_or_init(|| Regex::new(r#"(?:^|[^<])(<<-?\s*['"]?([A-Za-z_][A-Za-z0-9_]*)['"]?)"#).ok())
        .as_ref()
}

fn heredocs_of(line: &str) -> Vec<(Range<usize>, String)> {
    let Some(pattern) = heredoc_start() else {
        return Vec::new();
    };
    pattern
        .captures_iter(line)
        .filter_map(|found| Some((found.get(1)?.range(), found.get(2)?.as_str().to_owned())))
        .collect()
}

fn without_heredocs(command: &str) -> String {
    let mut kept = Vec::new();
    let mut open: VecDeque<String> = VecDeque::new();
    for line in command.lines() {
        if let Some(end) = open.front() {
            if line.trim() == end {
                open.pop_front();
            }
            continue;
        }
        let found = heredocs_of(line);
        let mut line = line.to_owned();
        for (marker, _) in found.iter().rev() {
            line.replace_range(marker.clone(), "");
        }
        kept.push(line);
        open.extend(found.into_iter().map(|(_, end)| end));
    }
    kept.join("\n")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Command(Vec<String>),
    Open,
    Close,
}

#[derive(Default)]
struct Splitter {
    parts: Vec<Part>,
    words: Vec<String>,
    word: String,
    in_word: bool,
}

impl Splitter {
    fn push(&mut self, c: char) {
        self.word.push(c);
        self.in_word = true;
    }

    fn end_word(&mut self) {
        if self.in_word {
            self.words.push(std::mem::take(&mut self.word));
            self.in_word = false;
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        if !self.words.is_empty() {
            let words = std::mem::take(&mut self.words);
            self.parts.push(Part::Command(words));
        }
    }

    fn parenthesis(&mut self, part: Part) {
        self.end_command();
        self.parts.push(part);
    }

    fn quoted(&mut self, chars: &mut Chars<'_>, close: char) {
        self.in_word = true;
        while let Some(c) = chars.next() {
            match c {
                c if c == close => return,
                '\\' if close == '"' => {
                    if let Some(next) = chars.next() {
                        self.push(next);
                    }
                }
                c => self.push(c),
            }
        }
    }

    fn escaped(&mut self, chars: &mut Chars<'_>) {
        match chars.next() {
            Some('\n') | None => {}
            Some(next) => self.push(next),
        }
    }
}

pub fn parts(command: &str) -> Vec<Part> {
    let text = without_heredocs(command);
    let mut split = Splitter::default();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => split.quoted(&mut chars, c),
            '\\' => split.escaped(&mut chars),
            ';' | '&' | '|' | '\n' => split.end_command(),
            '(' => split.parenthesis(Part::Open),
            ')' => split.parenthesis(Part::Close),
            c if c.is_whitespace() => split.end_word(),
            c => split.push(c),
        }
    }
    split.end_command();
    split.parts
}

pub fn simple_commands(command: &str) -> Vec<Vec<String>> {
    parts(command)
        .into_iter()
        .filter_map(|part| match part {
            Part::Command(words) => Some(program_words(&words)),
            Part::Open | Part::Close => None,
        })
        .filter(|words| !words.is_empty())
        .collect()
}

fn program_words(words: &[String]) -> Vec<String> {
    let mut rest = words;
    loop {
        let past = past_prefixes(rest);
        rest = match past.split_first() {
            Some((word, tail)) if LEADING_KEYWORDS.contains(&word.as_str()) => tail,
            Some((word, tail)) if runs_a_script(word, tail) => tail,
            _ => return without_git_folder(past),
        };
    }
}

fn without_git_folder(words: &[String]) -> Vec<String> {
    let Some((program, args)) = words.split_first() else {
        return Vec::new();
    };
    if program.rsplit('/').next() != Some("git") {
        return words.to_vec();
    }
    let mut rest = args;
    while let [option, _, tail @ ..] = rest
        && matches!(option.as_str(), "-C" | "-c")
    {
        rest = tail;
    }
    std::iter::once(program).chain(rest).cloned().collect()
}

fn runs_a_script(word: &str, tail: &[String]) -> bool {
    let program = word.rsplit('/').next().unwrap_or(word);
    SHELLS.contains(&program) && tail.first().is_some_and(|next| !next.starts_with('-'))
}

#[cfg(test)]
#[path = "shell_commands_tests.rs"]
mod tests;
