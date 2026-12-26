use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use super::action::{Called, bare_tool};
use crate::wire::shell_commands::simple_commands;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Vocabulary {
    pub repositories: Vec<String>,
    pub tools: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Push,
    Deploy,
    PullRequest,
    Merge,
    Rebase,
    Subagent,
    Release,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moment {
    Activity { any_of: Vec<Activity>, exact: bool },
    Tools(Vec<String>),
    Repository(String),
}

const ACTIVITIES: [Activity; 7] = [
    Activity::Push,
    Activity::Deploy,
    Activity::PullRequest,
    Activity::Merge,
    Activity::Rebase,
    Activity::Subagent,
    Activity::Release,
];
const REQUEST_STEPS: [&str; 7] = [
    "close", "comment", "create", "edit", "merge", "ready", "review",
];
const PLAIN_WORDS: &[&str] = &[
    "a", "an", "and", "another", "any", "branch", "change", "changes", "commit", "commits",
    "every", "first", "it", "marking", "of", "off", "on", "open", "opening", "or", "out", "ready",
    "starting", "the", "to", "work", "your",
];

impl Activity {
    fn said(self) -> &'static str {
        match self {
            Self::Push => r"(?i)\bpush(?:es|ed|ing)?\b",
            Self::Deploy => r"(?i)\bdeploy(?:s|ed|ing|ments?)?\b",
            Self::PullRequest => r"(?i)\b(?:pull|merge) requests?\b|\b[PM]Rs?\b",
            Self::Merge => r"(?i)\bmerg(?:e|es|ed|ing)\b",
            Self::Rebase => r"(?i)\brebas(?:e|es|ed|ing)\b",
            Self::Subagent => r"(?i)\bsubagents?\b",
            Self::Release => r"(?i)\breleas(?:e|es|ed|ing)\b",
        }
    }

    fn seen_by(self) -> &'static str {
        match self {
            Self::Push => "push|fleet_commit",
            Self::Deploy => "deploy|start-proxy",
            Self::PullRequest => {
                r"pull.?request|merge.?request|\m[pm]rs?\M|temet-work ready|fleet_commit"
            }
            Self::Merge => r"\mmerg",
            Self::Rebase => r"\mrebas",
            Self::Subagent => r"subagent|^(?:agent|task|workflow)\M",
            Self::Release => r"\mreleas",
        }
    }

    fn needles(self) -> &'static [&'static str] {
        match self {
            Self::Push => &["push", "fleet_commit"],
            Self::Deploy => &["deploy", "start-proxy"],
            Self::PullRequest => &["gh pr", "glab mr"],
            Self::Merge => &["merge"],
            Self::Rebase => &["rebase"],
            Self::Subagent => &["Agent", "Task", "Workflow"],
            Self::Release => &[],
        }
    }

    fn is_run_by(self, run: &[String]) -> bool {
        let mut words = run.iter().map(String::as_str);
        let program = words
            .next()
            .map_or("", |word| word.rsplit('/').next().unwrap_or(word));
        let mut plain = words.filter(|word| !word.starts_with('-'));
        let (first, second) = (plain.next(), plain.next());
        match self {
            Self::Push => program == "git" && first == Some("push"),
            Self::Deploy => program.contains("deploy") || program.starts_with("start-proxy"),
            Self::PullRequest => {
                matches!((program, first), ("gh", Some("pr")) | ("glab", Some("mr")))
                    && second.is_some_and(|step| REQUEST_STEPS.contains(&step))
            }
            Self::Merge => {
                (program == "git" && first == Some("merge"))
                    || (matches!(program, "gh" | "glab") && second == Some("merge"))
            }
            Self::Rebase => program == "git" && first == Some("rebase"),
            Self::Subagent | Self::Release => false,
        }
    }

    fn done_by(self, call: &Called<'_>) -> bool {
        let tool = bare_tool(call.tool);
        match self {
            Self::Push if tool == "fleet_commit" => true,
            Self::Subagent => matches!(tool, "Agent" | "Task" | "Workflow"),
            _ => call.command.is_some_and(|command| {
                simple_commands(command)
                    .iter()
                    .any(|run| self.is_run_by(run))
            }),
        }
    }
}

fn pattern(text: &str) -> Option<Regex> {
    Regex::new(text).ok()
}

static LEADING: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"(?i)^(?:before|after|when|whenever|while|once|during)\s+(?:you\s+)?([^,:;.]{3,160}?)[,:;.]",
    )
});
static SOMEONE_SAYS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"(?i)\b(?:asks?|asked|says?|said|told|tells?|wants?|dawid|operator)\b")
});
static NAMED: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"§(\d+)§"));
static CHOICES: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\s+or\s+"));
static KNOWN: LazyLock<Vec<(Option<Regex>, Activity)>> = LazyLock::new(|| {
    ACTIVITIES
        .iter()
        .map(|activity| (pattern(activity.said()), *activity))
        .collect()
});

fn activities(text: &str) -> Vec<Activity> {
    KNOWN
        .iter()
        .filter(|(said, _)| said.as_ref().is_some_and(|said| said.is_match(text)))
        .map(|(_, activity)| *activity)
        .collect()
}

fn says_nothing_more(clause: &str) -> bool {
    let rest = KNOWN
        .iter()
        .filter_map(|(said, _)| said.as_ref())
        .fold(clause.to_owned(), |rest, said| {
            said.replace_all(&rest, " ").into_owned()
        });
    rest.split_whitespace()
        .all(|word| PLAIN_WORDS.contains(&word.to_lowercase().as_str()))
}

fn every_choice_is_known(clause: &str) -> bool {
    let Some(choices) = CHOICES.as_ref() else {
        return false;
    };
    let choices: Vec<&str> = choices.split(clause).collect();
    let Some((last, others)) = choices.split_last() else {
        return false;
    };
    !activities(last).is_empty()
        && others
            .iter()
            .all(|choice| !activities(choice).is_empty() || !choice.contains(' '))
}

fn tools_in(clause: &str, spans: &[String], known: &HashSet<String>) -> Vec<String> {
    let Some(named) = NAMED.as_ref() else {
        return Vec::new();
    };
    named
        .captures_iter(clause)
        .filter_map(|found| spans.get(found[1].parse::<usize>().ok()?))
        .map(|span| bare_tool(span))
        .filter(|name| known.contains(*name))
        .map(str::to_owned)
        .collect()
}

fn repository_of(sentence: &str, repositories: &[String]) -> Option<Moment> {
    let rest = sentence.strip_prefix("In ").unwrap_or(sentence);
    let inside = rest.len() < sentence.len();
    repositories
        .iter()
        .find(|name| {
            rest.strip_prefix(name.as_str()).is_some_and(|after| {
                after.starts_with("'s ") || (inside && after.starts_with([',', ' ', ':']))
            })
        })
        .map(|name| Moment::Repository(name.clone()))
}

pub(super) fn moment_of(sentence: &str, spans: &[String], known: &Vocabulary) -> Option<Moment> {
    if let Some(repository) = repository_of(sentence, &known.repositories) {
        return Some(repository);
    }
    let leading = LEADING.as_ref()?.captures(sentence)?;
    let clause = leading.get(1)?.as_str();
    if SOMEONE_SAYS.as_ref()?.is_match(clause) {
        return None;
    }
    let tools = tools_in(clause, spans, &known.tools);
    if !tools.is_empty() && !clause.contains(" or ") {
        return Some(Moment::Tools(tools));
    }
    let any_of = activities(clause);
    (!any_of.is_empty() && every_choice_is_known(clause)).then(|| Moment::Activity {
        any_of,
        exact: says_nothing_more(clause),
    })
}

impl Moment {
    pub fn seen_by(&self) -> String {
        match self {
            Self::Activity { any_of, .. } => any_of
                .iter()
                .map(|activity| activity.seen_by())
                .collect::<Vec<_>>()
                .join("|"),
            Self::Tools(tools) => tools.join("|"),
            Self::Repository(name) => regex::escape(name),
        }
    }

    pub fn needles(&self) -> Vec<&'static str> {
        match self {
            Self::Activity {
                any_of,
                exact: true,
            } => any_of
                .iter()
                .flat_map(|activity| activity.needles())
                .copied()
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn came_with(&self, call: &Called<'_>) -> bool {
        match self {
            Self::Activity {
                any_of,
                exact: true,
            } => any_of.iter().any(|activity| activity.done_by(call)),
            _ => false,
        }
    }

    pub fn is_exact(&self) -> bool {
        matches!(self, Self::Activity { exact: true, .. })
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Activity { .. } => "activity",
            Self::Tools(_) => "tool",
            Self::Repository(_) => "repository",
        }
    }
}

#[cfg(test)]
#[path = "moment_tests.rs"]
mod tests;
