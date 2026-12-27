use std::sync::OnceLock;

use regex::Regex;

use super::author::{Authorship, Proof};
use super::author_text::added_lines;
use super::git_calls::path_said;
use super::script_writes::only_target;
use crate::change_record::ShellRun;

type Known = OnceLock<Option<Regex>>;

pub fn pattern(known: &'static Known, text: &str) -> Option<&'static Regex> {
    known.get_or_init(|| Regex::new(text).ok()).as_ref()
}

fn heredoc_start() -> Option<&'static Regex> {
    static KNOWN: Known = OnceLock::new();
    pattern(&KNOWN, r#"<<-?\s*\\?['"]?([A-Za-z_]\w*)['"]?"#)
}

fn not_a_file() -> Option<&'static Regex> {
    static KNOWN: Known = OnceLock::new();
    pattern(&KNOWN, r"\d?>&\d|\d?>\s*/dev/null|&>\s*/dev/null")
}

fn redirect() -> Option<&'static Regex> {
    static KNOWN: Known = OnceLock::new();
    pattern(
        &KNOWN,
        r#"(?:>>?|\btee(?:\s+-a)?)\s*("[^"]*"|'[^']*'|[^\s;&|<>()]+)"#,
    )
}

fn interpreter() -> Option<&'static Regex> {
    static KNOWN: Known = OnceLock::new();
    pattern(&KNOWN, r"\b(?:python3?|node|bun|deno)\b[^|;&]*$")
}

struct Heredoc<'a> {
    before: String,
    head: &'a str,
    body: String,
}

fn heredocs(command: &str) -> Vec<Heredoc<'_>> {
    let Some(start) = heredoc_start() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut before = String::new();
    let mut lines = command.lines();
    while let Some(head) = lines.next() {
        let starts: Vec<(usize, &str)> = start
            .captures_iter(head)
            .filter_map(|one| Some((one.get(0)?.start(), one.get(1)?.as_str())))
            .filter(|(at, _)| !head[..*at].ends_with('<'))
            .collect();
        for (_, end) in &starts {
            let body: Vec<&str> = lines
                .by_ref()
                .take_while(|line| line.trim() != *end)
                .collect();
            if let [(at, _)] = starts[..] {
                found.push(Heredoc {
                    before: format!("{before}{}", &head[..at]),
                    head,
                    body: body.join("\n"),
                });
            }
        }
        before.push_str(head);
        before.push('\n');
    }
    found
}

fn unquoted(word: &str) -> &str {
    word.trim_matches(['"', '\''])
}

impl Heredoc<'_> {
    fn redirected_to(&self) -> Vec<String> {
        let Some((noise, redirect)) = not_a_file().zip(redirect()) else {
            return Vec::new();
        };
        let head = noise.replace_all(self.head, "");
        redirect
            .captures_iter(&head)
            .filter_map(|one| Some(unquoted(one.get(1)?.as_str()).to_owned()))
            .collect()
    }

    fn is_written_to(&self, file: &str) -> bool {
        let is_the_file =
            |target: &String| path_said(&self.before, target).as_deref() == Some(file);
        let redirected = self.redirected_to();
        if !redirected.is_empty() {
            return redirected.iter().all(is_the_file);
        }
        interpreter().is_some_and(|runs| runs.is_match(&self.before))
            && only_target(&self.body).as_ref().is_some_and(is_the_file)
    }
}

pub fn writes_every_line(command: &str, file: &str, before: Option<&str>, after: &str) -> bool {
    let lines = added_lines(before, after);
    !lines.is_empty()
        && heredocs(command)
            .iter()
            .filter(|one| one.is_written_to(file))
            .any(|one| lines.iter().all(|line| one.body.contains(line)))
}

pub fn whole_only_if_written(
    who: Authorship,
    runs: &[ShellRun],
    file: &str,
    (before, after): (Option<&str>, &str),
) -> Authorship {
    let Authorship::Proven {
        session,
        tool_use_id,
        by: Proof::WholeText,
    } = who
    else {
        return who;
    };
    let is_written = runs
        .iter()
        .filter(|run| run.tool_use_id == tool_use_id)
        .filter_map(|run| run.command.as_deref())
        .any(|command| writes_every_line(command, file, before, after));
    let by = if is_written {
        Proof::WholeText
    } else {
        Proof::CommandText
    };
    Authorship::Proven {
        session,
        tool_use_id,
        by,
    }
}

#[cfg(test)]
#[path = "author_trace_tests.rs"]
mod tests;
