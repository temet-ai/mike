use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use super::action::{Action, Called, bare_tool};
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
    Commit,
    Review,
    Issue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moment {
    Activity {
        any_of: Vec<Activity>,
        commands: Vec<Action>,
        exact: bool,
    },
    Tools(Vec<String>),
    Repository(String),
}

const ACTIVITIES: [Activity; 10] = [
    Activity::Push,
    Activity::Deploy,
    Activity::PullRequest,
    Activity::Merge,
    Activity::Rebase,
    Activity::Subagent,
    Activity::Release,
    Activity::Commit,
    Activity::Review,
    Activity::Issue,
];
const NO_ACT: [&str; 4] = ["--dry-run", "--help", "--version", "-h"];
const NO_DEPLOY: [&str; 4] = ["--check", "--list", "--plan", "--status"];
const NO_COMMIT: [&str; 3] = ["--long", "--porcelain", "--short"];
const NO_MERGE: [&str; 6] = [
    "--abort",
    "--continue",
    "--disable-auto",
    "--no-commit",
    "--quit",
    "--undo",
];
const NO_REBASE: [&str; 6] = [
    "--abort",
    "--continue",
    "--edit-todo",
    "--quit",
    "--show-current-patch",
    "--skip",
];
const ONLY_IN_THE_BROWSER: [&str; 2] = ["--web", "-w"];
const NO_TARGET: [&str; 21] = [
    "build", "check", "config", "diff", "history", "info", "key", "keys", "list", "log", "logs",
    "plan", "preview", "run", "runs", "show", "status", "test", "tests", "verify", "watch",
];
const PLAIN_WORDS: &[&str] = &[
    "a", "an", "and", "another", "any", "branch", "change", "changes", "commit", "commits",
    "every", "first", "it", "of", "off", "on", "open", "opening", "or", "out", "starting", "the",
    "to", "work", "your",
];

fn is_a_deploy(program: &str) -> bool {
    let name = program.strip_suffix(".sh").unwrap_or(program);
    name == "deploy"
        || name == "start-proxy"
        || name.strip_prefix("deploy-").is_some_and(|target| {
            !target.is_empty()
                && target.chars().all(|c| c.is_ascii_lowercase())
                && !NO_TARGET.contains(&target)
        })
}

fn only_removes(given: &[String]) -> bool {
    given.iter().any(|word| {
        let is_short = word.starts_with('-') && !word.starts_with("--");
        word == "--delete" || word.starts_with(':') || (is_short && word.contains(['d', 'n']))
    })
}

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
            Self::Commit => {
                r"(?i)\bcommitting\b|^(?:(?:a|an|the|any|every|each|your)\s+)?(?:git\s+)?commit\b"
            }
            Self::Review => r"(?i)\breview(?:s|ed|ing)?\b",
            Self::Issue => {
                r"(?i)\b(?:fil(?:e|es|ed|ing)|open(?:s|ed|ing)?|creat(?:e|es|ed|ing))\s+(?:(?:a|an|the|any|new|another|github)\s+)*issues?\b"
            }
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
            Self::Commit => "commit",
            Self::Review => "review",
            Self::Issue => r"\missues?\M",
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
            Self::Commit => &["commit"],
            Self::Review => &["review"],
            Self::Issue => &["issue"],
        }
    }

    fn is_run_by(self, run: &[String]) -> bool {
        let Some((program, given)) = run.split_first() else {
            return false;
        };
        let program = program.rsplit('/').next().unwrap_or(program);
        let has = |flags: &[&str]| given.iter().any(|word| flags.contains(&word.as_str()));
        if has(&NO_ACT) {
            return false;
        }
        let mut plain = given
            .iter()
            .map(String::as_str)
            .filter(|word| !word.starts_with('-'));
        let ran = (program, plain.next(), plain.next());
        let on_a_request = matches!(ran, ("gh", Some("pr"), _) | ("glab", Some("mr"), _));
        let step = ran.2.filter(|_| on_a_request);
        match self {
            Self::Push => matches!(ran, ("git", Some("push"), _)) && !only_removes(given),
            Self::Deploy => is_a_deploy(program) && !has(&NO_DEPLOY),
            Self::PullRequest => step == Some("create") && !has(&ONLY_IN_THE_BROWSER),
            Self::Merge => {
                let by_git = matches!(ran, ("git", Some("merge"), _)) && !has(&["--squash"]);
                (by_git || step == Some("merge")) && !has(&NO_MERGE)
            }
            Self::Rebase => matches!(ran, ("git", Some("rebase"), _)) && !has(&NO_REBASE),
            Self::Commit => matches!(ran, ("git", Some("commit"), _)) && !has(&NO_COMMIT),
            Self::Review => step == Some("review") && !has(&ONLY_IN_THE_BROWSER),
            Self::Issue => {
                matches!(ran, ("gh" | "glab", Some("issue"), Some("create")))
                    && !has(&ONLY_IN_THE_BROWSER)
            }
            Self::Subagent | Self::Release => false,
        }
    }

    fn done_by(self, call: &Called<'_>) -> bool {
        let tool = bare_tool(call.tool);
        match self {
            Self::Commit if tool == "fleet_commit" => true,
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
static TRAILING: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"(?i)^(.*)\b(?:before|after|when|whenever|while|once|during)\s+(?:you\s+)?([^,:;.]{3,160}?)[.:;!]?$",
    )
});
static AHEAD_OF_IT: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^before\b[^§]*§\d+§\W*$|^[^§]*§\d+§\W*before\b[^§]*$"));
static ANOTHER_CONDITION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"(?i)^\W*(?:in|on|at|for|from|if|with|as|under|inside|per)\b|\b(?:if|unless|except|before|after|when|whenever|while|once|during|until|where|only)\b",
    )
});
static SOMEONE_SAYS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"(?i)\b(?:asks?|asked|says?|said|told|tells?|wants?|dawid|operator)\b")
});
static NAMED: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"§(\d+)§"));
static CHOICES: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\s+or\s+"));
static RUNS_ONE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)^\s*(?:re-?running|running|run|calling|call)\s+§(\d+)§\s*$"));
static KNOWN: LazyLock<Vec<(Option<Regex>, Activity)>> = LazyLock::new(|| {
    ACTIVITIES
        .iter()
        .map(|activity| (pattern(activity.said()), *activity))
        .collect()
});

fn activities(text: &str) -> Vec<Activity> {
    let mut found: Vec<Activity> = KNOWN
        .iter()
        .filter(|(said, _)| said.as_ref().is_some_and(|said| said.is_match(text)))
        .map(|(_, activity)| *activity)
        .collect();
    let is_done_to_a_request = |one: &Activity| matches!(one, Activity::Merge | Activity::Review);
    if !text.contains(" or ") && found.iter().any(is_done_to_a_request) {
        found.retain(|one| *one != Activity::PullRequest);
    }
    found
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

fn command_in(choice: &str, spans: &[String]) -> Option<Action> {
    let found = RUNS_ONE.as_ref()?.captures(choice)?;
    let action = Action::named_by(spans.get(found[1].parse::<usize>().ok()?)?)?;
    matches!(action, Action::Command(_)).then_some(action)
}

fn without_commands(clause: &str, spans: &[String]) -> (Vec<Action>, String) {
    let Some(choices) = CHOICES.as_ref() else {
        return (Vec::new(), clause.to_owned());
    };
    let mut commands = Vec::new();
    let mut others = Vec::new();
    for choice in choices.split(clause) {
        match command_in(choice, spans) {
            Some(command) => commands.push(command),
            None => others.push(choice),
        }
    }
    (commands, others.join(" or "))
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

fn words_in_order(command: &Action) -> String {
    let phrase = command.phrase();
    let mut words = phrase.split_whitespace();
    let program = words.next().unwrap_or_default();
    let program = program.rsplit('/').next().unwrap_or(program);
    std::iter::once(program)
        .chain(words)
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(".*")
}

pub(super) fn is_due_ahead_of_its_moment(sentence: &str) -> bool {
    AHEAD_OF_IT
        .as_ref()
        .is_some_and(|ahead| ahead.is_match(sentence))
}

pub(super) fn moment_of(sentence: &str, spans: &[String], known: &Vocabulary) -> Option<Moment> {
    if let Some(repository) = repository_of(sentence, &known.repositories) {
        return Some(repository);
    }
    if let Some(leading) = LEADING.as_ref()?.captures(sentence) {
        return of_clause(leading.get(1)?.as_str(), spans, known);
    }
    let trailing = TRAILING.as_ref()?.captures(sentence)?;
    let is_the_only_condition = !ANOTHER_CONDITION
        .as_ref()?
        .is_match(trailing.get(1)?.as_str());
    match of_clause(trailing.get(2)?.as_str(), spans, known)? {
        Moment::Activity {
            any_of,
            commands,
            exact,
        } => Some(Moment::Activity {
            any_of,
            commands,
            exact: exact && is_the_only_condition,
        }),
        other => Some(other),
    }
}

fn of_clause(clause: &str, spans: &[String], known: &Vocabulary) -> Option<Moment> {
    if SOMEONE_SAYS.as_ref()?.is_match(clause) {
        return None;
    }
    let tools = tools_in(clause, spans, &known.tools);
    if !tools.is_empty() && !clause.contains(" or ") {
        return Some(Moment::Tools(tools));
    }
    let (commands, rest) = without_commands(clause, spans);
    let any_of = activities(&rest);
    let is_known = if rest.is_empty() {
        !commands.is_empty()
    } else {
        !any_of.is_empty() && every_choice_is_known(&rest)
    };
    is_known.then(|| Moment::Activity {
        any_of,
        commands,
        exact: says_nothing_more(&rest),
    })
}

impl Moment {
    pub fn seen_by(&self) -> String {
        match self {
            Self::Activity {
                any_of, commands, ..
            } => any_of
                .iter()
                .map(|activity| activity.seen_by().to_owned())
                .chain(commands.iter().map(words_in_order))
                .collect::<Vec<_>>()
                .join("|"),
            Self::Tools(tools) => tools.join("|"),
            Self::Repository(name) => regex::escape(name),
        }
    }

    pub fn needles(&self) -> Vec<&str> {
        match self {
            Self::Activity {
                any_of,
                commands,
                exact: true,
            } => {
                let mut needles: Vec<&str> = commands.iter().map(Action::needle).collect();
                needles.extend(any_of.iter().flat_map(|activity| activity.needles()));
                needles
            }
            _ => Vec::new(),
        }
    }

    pub fn came_with(&self, call: &Called<'_>) -> bool {
        match self {
            Self::Activity {
                any_of,
                commands,
                exact: true,
            } => {
                any_of.iter().any(|activity| activity.done_by(call))
                    || commands
                        .iter()
                        .any(|command| command.done_without(call, &NO_ACT))
            }
            _ => false,
        }
    }

    pub fn came_with_a(&self, move_of_git: &str) -> bool {
        let made = match move_of_git {
            "push" => Activity::Push,
            "commit" => Activity::Commit,
            _ => return false,
        };
        matches!(self, Self::Activity { any_of, exact: true, .. } if any_of.contains(&made))
    }

    pub(super) fn is_a_run_of(&self, action: &Action) -> bool {
        matches!(self, Self::Activity { commands, .. } if commands.contains(action))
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
