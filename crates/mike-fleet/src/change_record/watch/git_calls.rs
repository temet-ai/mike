use std::path::{Component, Path, PathBuf};
use std::str::Chars;
use std::sync::OnceLock;

use regex::Regex;

const WRAPPERS: &[&str] = &[
    "env", "command", "exec", "nohup", "time", "builtin", "sudo", "nice",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dir {
    Said(String),
    Assumed(String),
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCall {
    pub dir: Dir,
    pub subcommand: String,
}

struct Folders {
    here: Dir,
    before: Dir,
    pushed: Vec<Dir>,
}

impl Folders {
    fn starting_in(cwd: Option<&str>) -> Self {
        let here = cwd
            .filter(|cwd| cwd.starts_with('/'))
            .map_or(Dir::Unknown, |cwd| Dir::Assumed(normal(Path::new(cwd))));
        Self {
            here,
            before: Dir::Unknown,
            pushed: Vec::new(),
        }
    }

    fn go(&mut self, to: Dir) {
        self.before = std::mem::replace(&mut self.here, to);
    }

    fn follow(&mut self, program: &str, args: &[String]) -> bool {
        match program {
            "cd" => self.go(self.entered(args)),
            "pushd" => {
                self.pushed.push(self.here.clone());
                self.go(self.entered(args));
            }
            "popd" => {
                let back = self.pushed.pop().unwrap_or(Dir::Unknown);
                self.go(back);
            }
            _ => return false,
        }
        true
    }

    fn entered(&self, args: &[String]) -> Dir {
        match args
            .iter()
            .find(|arg| *arg == "-" || !arg.starts_with('-'))
            .map(String::as_str)
        {
            Some("-") => self.before.clone(),
            Some(folder) => resolve(&self.here, folder),
            None => Dir::Unknown,
        }
    }
}

pub fn git_calls(command: &str, cwd: Option<&str>) -> Vec<GitCall> {
    let mut folders = Folders::starting_in(cwd);
    let mut calls = Vec::new();
    for words in simple_commands(&without_heredoc_bodies(command)) {
        match past_prefixes(&words).split_first() {
            Some((first, rest)) if folders.follow(first, rest) => {}
            Some((first, rest)) if is_git(first) => calls.extend(git_call(&folders.here, rest)),
            _ => {}
        }
    }
    calls
}

fn is_git(word: &str) -> bool {
    word == "git" || word.ends_with("/git")
}

fn git_call(dir: &Dir, args: &[String]) -> Option<GitCall> {
    let mut dir = dir.clone();
    let mut each = args.iter();
    while let Some(arg) = each.next() {
        match arg.as_str() {
            "-C" => dir = resolve(&dir, each.next()?),
            "-c" => {
                each.next();
            }
            "--git-dir" | "--work-tree" => {
                each.next();
                dir = Dir::Unknown;
            }
            other if other.starts_with("--git-dir=") || other.starts_with("--work-tree=") => {
                dir = Dir::Unknown;
            }
            other if other.starts_with('-') => {}
            subcommand => {
                return Some(GitCall {
                    dir,
                    subcommand: subcommand.to_owned(),
                });
            }
        }
    }
    None
}

fn resolve(dir: &Dir, text: &str) -> Dir {
    if text.is_empty() || text.contains(['$', '~', '*', '`', '{']) {
        return Dir::Unknown;
    }
    if text.starts_with('/') {
        return Dir::Said(normal(Path::new(text)));
    }
    match dir {
        Dir::Said(base) => Dir::Said(normal(&Path::new(base).join(text))),
        Dir::Assumed(base) => Dir::Assumed(normal(&Path::new(base).join(text))),
        Dir::Unknown => Dir::Unknown,
    }
}

fn normal(path: &Path) -> String {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out.to_string_lossy().into_owned()
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        name.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn past_prefixes(words: &[String]) -> &[String] {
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
        .get_or_init(|| Regex::new(r#"(?:^|[^<])<<-?\s*['"]?([A-Za-z_][A-Za-z0-9_]*)['"]?"#).ok())
        .as_ref()
}

fn without_heredoc_bodies(command: &str) -> String {
    let mut kept = Vec::new();
    let mut until: Option<String> = None;
    for line in command.lines() {
        if let Some(end) = &until {
            if line.trim() == end {
                until = None;
            }
            continue;
        }
        kept.push(line);
        until = heredoc_start()
            .and_then(|pattern| pattern.captures(line))
            .and_then(|found| found.get(1))
            .map(|delimiter| delimiter.as_str().to_owned());
    }
    kept.join("\n")
}

#[derive(Default)]
struct Splitter {
    commands: Vec<Vec<String>>,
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
            self.commands.push(std::mem::take(&mut self.words));
        }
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

fn simple_commands(text: &str) -> Vec<Vec<String>> {
    let mut split = Splitter::default();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => split.quoted(&mut chars, c),
            '\\' => split.escaped(&mut chars),
            ';' | '&' | '|' | '\n' | '(' | ')' => split.end_command(),
            c if c.is_whitespace() => split.end_word(),
            c => split.push(c),
        }
    }
    split.end_command();
    split.commands
}

#[cfg(test)]
#[path = "git_calls_tests.rs"]
mod tests;
