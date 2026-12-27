use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

mod parts;
mod walk;

use parts::parts;
use walk::Shell;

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

pub fn git_calls(command: &str, cwd: Option<&str>) -> Vec<GitCall> {
    let mut shell = Shell::starting_in(cwd);
    let mut calls = Vec::new();
    for part in &parts(&without_heredoc_bodies(command)) {
        if let Some((program, args)) = past_prefixes(shell.command(part)).split_first()
            && !shell.folders.follow(program, args)
            && is_git(program)
        {
            calls.extend(git_call(&shell.folders.here, args));
        }
    }
    calls
}

pub fn path_said(before: &str, target: &str) -> Option<String> {
    let mut shell = Shell::starting_in(None);
    for part in &parts(&without_heredoc_bodies(before)) {
        if let Some((program, args)) = past_prefixes(shell.command(part)).split_first() {
            shell.folders.follow(program, args);
        }
    }
    match resolve(&shell.folders.here, target) {
        Dir::Said(path) => Some(path),
        Dir::Assumed(_) | Dir::Unknown => None,
    }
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

#[cfg(test)]
#[path = "git_calls_tests.rs"]
mod tests;
