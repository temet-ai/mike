use super::steps::Step;
use crate::dossier::build::checks::check_kind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum May {
    Yes,
    No,
    Unsure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShipKind {
    Commit,
    Push,
    PullRequest,
    Merge,
    Release,
    Deploy,
}

impl ShipKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Push => "push",
            Self::PullRequest => "pull_request",
            Self::Merge => "merge",
            Self::Release => "release",
            Self::Deploy => "deploy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effect {
    pub check: May,
    pub ship: May,
    pub check_kind: Option<&'static str>,
    pub ship_kind: Option<ShipKind>,
}

const NEITHER: Effect = Effect {
    check: May::No,
    ship: May::No,
    check_kind: None,
    ship_kind: None,
};

const UNKNOWN: Effect = Effect {
    check: May::Unsure,
    ship: May::Unsure,
    check_kind: None,
    ship_kind: None,
};

const READS_A_CHECK: Effect = Effect {
    check: May::Unsure,
    ..NEITHER
};

const INERT_PROGRAMS: [&str; 64] = [
    "[", "[[", ":", "awk", "basename", "break", "cat", "cd", "chmod", "column", "comm", "continue",
    "cp", "cut", "date", "declare", "df", "diff", "dirname", "done", "du", "echo", "esac", "exit",
    "export", "fi", "file", "for", "grep", "head", "jq", "kill", "ln", "local", "ls", "mkdir",
    "mktemp", "mv", "nl", "pgrep", "printf", "ps", "pwd", "read", "readlink", "realpath", "return",
    "rg", "rm", "sed", "seq", "set", "sleep", "sort", "stat", "tail", "tee", "test", "touch", "tr",
    "true", "uniq", "wc", "which",
];

const PASS_THROUGH: [&str; 8] = ["cd", "export", "set", "source", ":", "true", "pwd", "mkdir"];

const INERT_GIT: [&str; 31] = [
    "add",
    "blame",
    "branch",
    "checkout",
    "clean",
    "clone",
    "config",
    "describe",
    "diff",
    "fetch",
    "grep",
    "init",
    "log",
    "ls-files",
    "ls-remote",
    "ls-tree",
    "merge-base",
    "mv",
    "reflog",
    "remote",
    "reset",
    "restore",
    "rev-list",
    "rev-parse",
    "rm",
    "shortlog",
    "show",
    "stash",
    "status",
    "switch",
    "worktree",
];

const DOES_NOT_ACT: [&str; 6] = ["--dry-run", "--status", "--check", "--help", "-h", "--list"];

fn ships(kind: ShipKind) -> Effect {
    Effect {
        ship: May::Yes,
        ship_kind: Some(kind),
        ..NEITHER
    }
}

pub fn git_subcommand(words: &[String]) -> Option<&str> {
    let mut rest = words.iter().skip(1);
    while let Some(word) = rest.next() {
        if matches!(word.as_str(), "-C" | "-c" | "--git-dir" | "--work-tree") {
            rest.next();
        } else if !word.starts_with('-') {
            return Some(word);
        }
    }
    None
}

fn git(words: &[String]) -> Effect {
    match git_subcommand(words) {
        Some("commit") => ships(ShipKind::Commit),
        Some("push") => ships(ShipKind::Push),
        Some(sub) if INERT_GIT.contains(&sub) => NEITHER,
        None => NEITHER,
        Some(_) => Effect {
            ship: May::Unsure,
            ..NEITHER
        },
    }
}

fn forge(words: &[String]) -> Effect {
    let word = |at: usize| words.get(at).map(String::as_str).unwrap_or_default();
    match (word(1), word(2)) {
        ("pr" | "mr", "create") => ships(ShipKind::PullRequest),
        ("pr" | "mr", "merge") => ships(ShipKind::Merge),
        ("release", "create") => ships(ShipKind::Release),
        ("pr" | "mr" | "issue" | "repo" | "release", "view" | "list" | "diff" | "status")
        | ("issue", "create" | "comment" | "edit" | "close")
        | ("pr" | "mr", "comment" | "edit" | "review")
        | ("auth" | "search" | "label", _) => NEITHER,
        ("pr", "checks") | ("run", _) => READS_A_CHECK,
        _ => UNKNOWN,
    }
}

pub fn program_name(words: &[String]) -> &str {
    words
        .first()
        .and_then(|word| word.rsplit('/').next())
        .unwrap_or_default()
}

fn script(words: &[String]) -> Option<&[String]> {
    match program_name(words) {
        "bash" | "sh" | "zsh" if words.get(1).is_some_and(|word| !word.starts_with('-')) => {
            words.get(1..)
        }
        _ => None,
    }
}

fn deploys(words: &[String]) -> bool {
    let name = program_name(words);
    let verbs: Vec<&str> = words.iter().skip(1).take(2).map(String::as_str).collect();
    name.contains("deploy")
        || (name == "kubectl" && matches!(verbs.as_slice(), ["apply", ..] | ["rollout", "restart"]))
}

fn runs_another_program(words: &[String]) -> bool {
    let has = |options: &[&str]| {
        words
            .iter()
            .any(|word| options.iter().any(|option| word.starts_with(option)))
    };
    match program_name(words) {
        "find" => has(&["-exec", "-ok"]),
        "git" => git_subcommand(words) == Some("grep") && has(&["-O", "--open-files"]),
        "rg" => has(&["--pre=", "--pre_"]) || words.iter().any(|word| word == "--pre"),
        "sort" => has(&["--compress-program"]),
        _ => false,
    }
}

pub fn effect(step: &Step) -> Effect {
    let words = script(&step.words).unwrap_or(&step.words);
    let does_not_act = words
        .iter()
        .any(|word| DOES_NOT_ACT.contains(&word.as_str()));
    let found = match program_name(words) {
        "git" | "rg" | "sort" if runs_another_program(words) => UNKNOWN,
        "git" => git(words),
        "gh" | "glab" => forge(words),
        "sed" | "" => NEITHER,
        name if INERT_PROGRAMS.contains(&name) => NEITHER,
        "find" if !runs_another_program(words) => NEITHER,
        _ if deploys(words) => Effect {
            check: May::Unsure,
            ..ships(ShipKind::Deploy)
        },
        _ => check_kind(&words.join(" ")).map_or(UNKNOWN, |kind| Effect {
            check: May::Yes,
            check_kind: Some(kind),
            ..NEITHER
        }),
    };
    let says_so_in_quotes = words
        .iter()
        .filter_map(|word| word.strip_suffix('_'))
        .any(|option| DOES_NOT_ACT.contains(&option));
    let ship = match found.ship {
        May::Yes if does_not_act => May::No,
        May::Yes if says_so_in_quotes => May::Unsure,
        _ => return found,
    };
    Effect {
        ship,
        ship_kind: None,
        ..found
    }
}

pub fn passes_through(step: &Step) -> bool {
    PASS_THROUGH.contains(&program_name(&step.words))
}

pub fn writes_the_tree(step: &Step) -> bool {
    if step.within.iter().any(writes_the_tree) {
        return true;
    }
    let words = &step.words;
    match program_name(words) {
        "sed" | "perl" => words
            .iter()
            .any(|word| word.starts_with("-i") || word == "-pi"),
        "patch" => true,
        "git" => matches!(
            git_subcommand(words),
            Some("apply" | "checkout" | "restore" | "reset" | "revert" | "rebase" | "merge" | "am")
        ),
        _ => false,
    }
}

const INERT_TOOLS: [&str; 28] = [
    "AskUserQuestion",
    "CronList",
    "Edit",
    "EnterPlanMode",
    "ExitPlanMode",
    "Glob",
    "Grep",
    "LS",
    "ListAgents",
    "ListMcpResourcesTool",
    "MultiEdit",
    "NotebookEdit",
    "ReadNotifications",
    "ScheduleWakeup",
    "SendMessage",
    "SendUserFile",
    "StructuredOutput",
    "TaskCreate",
    "TaskGet",
    "TaskList",
    "TaskStop",
    "TaskUpdate",
    "TodoWrite",
    "ToolSearch",
    "WebSearch",
    "Write",
    "list_agents",
    "update_plan",
];

const INERT_FAMILIES: [&str; 7] = [
    "mcp__tether__",
    "mcp__mike__find_",
    "mcp__mike__get_",
    "mcp__mike__list_",
    "mcp__mike__search_",
    "mcp__mike__send_session_message",
    "mcp__mike__write_session_note",
];

const LOOKS_AT_A_PAGE: [&str; 4] = [
    "WebFetch",
    "mcp__claude-in-chrome__",
    "mcp__playwright__",
    "TaskOutput",
];

const PICTURES: [&str; 6] = [".png", ".jpg", ".jpeg", ".gif", ".webp", ".pdf"];

fn is_picture(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    PICTURES.iter().any(|end| path.ends_with(end))
}

pub fn tool_effect(tool_name: &str, file_path: Option<&str>) -> Effect {
    let in_family = |families: &[&str]| families.iter().any(|name| tool_name.starts_with(name));
    if INERT_TOOLS.contains(&tool_name) || in_family(&INERT_FAMILIES) {
        return NEITHER;
    }
    if tool_name == "Read" {
        return if file_path.is_some_and(is_picture) {
            READS_A_CHECK
        } else {
            NEITHER
        };
    }
    if in_family(&LOOKS_AT_A_PAGE) {
        return READS_A_CHECK;
    }
    UNKNOWN
}

pub fn edits_the_tree(tool_name: &str) -> bool {
    matches!(
        tool_name,
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" | "apply_patch"
    )
}

#[cfg(test)]
#[path = "effect_tests.rs"]
mod tests;
