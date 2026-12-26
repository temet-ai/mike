use std::iter::Peekable;
use std::str::Chars;
use std::sync::LazyLock;

use regex::Regex;

const LEADING_WORDS: &[&str] = &[
    "sudo", "nohup", "time", "exec", "command", "env", "nice", "{", "!", "do", "then", "else",
    "if", "while", "until",
];
const SHELLS: [&str; 3] = ["bash", "sh", "zsh"];
const MAX_NESTING: usize = 2;

static HEREDOC: LazyLock<Regex> = LazyLock::new(|| pattern(r#"<<-?\s*['"]?(\w+)['"]?"#));

pub(super) fn pattern(source: &str) -> Regex {
    match Regex::new(source) {
        Ok(compiled) => compiled,
        Err(error) => panic!("invalid discovery pattern {source:?}: {error}"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Segment {
    pub(super) program: String,
    pub(super) arguments: Vec<String>,
    pub(super) assigned: Vec<(String, String)>,
    pub(super) written: Vec<String>,
    pub(super) exit_carries: bool,
}

#[derive(Default)]
struct Lexer {
    segments: Vec<(Vec<String>, bool)>,
    words: Vec<String>,
    word: Option<String>,
}

impl Lexer {
    fn push(&mut self, ch: char) {
        self.word.get_or_insert_with(String::new).push(ch);
    }

    fn end_word(&mut self) {
        self.words.extend(self.word.take());
    }

    fn end_segment(&mut self, continues_on_success: bool) {
        self.end_word();
        if !self.words.is_empty() {
            self.segments
                .push((std::mem::take(&mut self.words), continues_on_success));
        }
    }

    fn in_redirect(&self) -> bool {
        self.word.as_deref().is_some_and(|word| word.ends_with('>'))
    }
}

fn without_heredocs(command: &str) -> String {
    let mut kept = Vec::new();
    let mut until: Option<&str> = None;
    for line in command.lines() {
        if let Some(end) = until {
            if line.trim() == end {
                until = None;
            }
            continue;
        }
        kept.push(line);
        until = HEREDOC
            .captures(line)
            .and_then(|found| found.get(1))
            .map(|end| end.as_str());
    }
    kept.join("\n")
}

fn quoted(chars: &mut Peekable<Chars<'_>>, quote: char, lexer: &mut Lexer) {
    lexer.word.get_or_insert_with(String::new);
    while let Some(ch) = chars.next() {
        if ch == quote {
            return;
        }
        let kept = if ch == '\\' && quote == '"' {
            chars.next()
        } else {
            Some(ch)
        };
        if let Some(kept) = kept {
            lexer.push(kept);
        }
    }
}

fn separator(chars: &mut Peekable<Chars<'_>>, ch: char, lexer: &mut Lexer) {
    let next = chars.peek().copied();
    if ch == '&' && (lexer.in_redirect() || next == Some('>')) {
        lexer.push(ch);
        return;
    }
    let doubled = matches!(ch, '&' | '|') && next == Some(ch);
    if doubled {
        chars.next();
    }
    lexer.end_segment(ch == '&' && doubled);
}

fn split(command: &str) -> Vec<(Vec<String>, bool)> {
    let text = without_heredocs(command);
    let mut chars = text.chars().peekable();
    let mut lexer = Lexer::default();
    while let Some(ch) = chars.next() {
        match ch {
            '\'' | '"' => quoted(&mut chars, ch, &mut lexer),
            '\\' => {
                if let Some(next) = chars.next().filter(|next| *next != '\n') {
                    lexer.push(next);
                }
            }
            '#' if lexer.word.is_none() => while chars.next_if(|next| *next != '\n').is_some() {},
            ';' | '|' | '&' | '\n' | '(' | ')' => separator(&mut chars, ch, &mut lexer),
            space if space.is_whitespace() => lexer.end_word(),
            other => lexer.push(other),
        }
    }
    lexer.end_segment(false);
    lexer.segments
}

pub(super) fn assignment(word: &str) -> Option<(&str, &str)> {
    let (name, value) = word.split_once('=')?;
    let named = name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
    named.then_some((name, value))
}

fn is_limit(word: &str) -> bool {
    word.starts_with('-') || word.starts_with(|first: char| first.is_ascii_digit())
}

fn program_at(words: &[String]) -> usize {
    let mut index = 0;
    while let Some(word) = words.get(index) {
        index += if word == "timeout" {
            1 + words[index + 1..]
                .iter()
                .take_while(|word| is_limit(word))
                .count()
        } else if LEADING_WORDS.contains(&word.as_str()) || assignment(word).is_some() {
            1
        } else {
            return index;
        };
    }
    index
}

fn redirect_target(word: &str) -> Option<&str> {
    let (stream, rest) = word.split_once('>')?;
    let is_stream = stream == "&" || stream.chars().all(|ch| ch.is_ascii_digit());
    is_stream.then(|| rest.trim_start_matches('>'))
}

fn arguments_and_targets(words: &[String]) -> (Vec<String>, Vec<String>) {
    let (mut arguments, mut targets) = (Vec::new(), Vec::new());
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match redirect_target(word) {
            Some("") => targets.extend(words.next().cloned()),
            Some(target) if target.starts_with('&') => {}
            Some(target) => targets.push(target.to_owned()),
            None if word.starts_with('<') => {}
            None => arguments.push(word.clone()),
        }
    }
    (arguments, targets)
}

impl Segment {
    fn of(words: &[String], exit_carries: bool) -> Self {
        let at = program_at(words);
        let (arguments, written) = arguments_and_targets(words.get(at + 1..).unwrap_or_default());
        Self {
            program: words.get(at).cloned().unwrap_or_default(),
            arguments,
            assigned: words[..at]
                .iter()
                .filter_map(|word| assignment(word))
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
            written,
            exit_carries,
        }
    }

    pub(super) fn name(&self) -> &str {
        self.program.rsplit('/').next().unwrap_or_default()
    }

    pub(super) fn line(&self) -> String {
        std::iter::once(self.program.as_str())
            .chain(self.arguments.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(super) fn inner_command(&self) -> Option<&str> {
        let name = self.name();
        if SHELLS.contains(&name) {
            let flag = self
                .arguments
                .iter()
                .position(|word| word.starts_with('-') && word.ends_with('c'))?;
            return self.arguments.get(flag + 1).map(String::as_str);
        }
        let last = self.arguments.last().filter(|_| name == "ssh")?;
        last.contains(char::is_whitespace).then_some(last.as_str())
    }
}

fn nested(command: &str, depth: usize) -> Vec<Segment> {
    let raw = split(command);
    let mut carries = vec![true; raw.len()];
    for index in (0..raw.len().saturating_sub(1)).rev() {
        carries[index] = raw[index].1 && carries[index + 1];
    }
    let mut out = Vec::new();
    for ((words, _), carries) in raw.iter().zip(carries) {
        let segment = Segment::of(words, carries);
        let inner = segment
            .inner_command()
            .filter(|_| depth < MAX_NESTING)
            .map(|inner| nested(inner, depth + 1))
            .unwrap_or_default();
        out.push(segment);
        out.extend(inner.into_iter().map(|inner| Segment {
            exit_carries: inner.exit_carries && carries,
            ..inner
        }));
    }
    out
}

pub(super) fn segments(command: &str) -> Vec<Segment> {
    nested(command, 0)
}
