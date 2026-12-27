use std::sync::LazyLock;

use regex::Regex;

use crate::dossier::turn_receipts::effect::{
    Effect, May, ShipKind, git_subcommand, program_name, tool_effect,
};
use crate::dossier::turn_receipts::steps::Step;
use crate::dossier::turn_receipts::{Call, EffectsOf};

pub const STRICT: EffectsOf = EffectsOf {
    step: of_a_step,
    tool: of_a_tool,
};

pub const NEITHER: Effect = Effect {
    check: May::No,
    ship: May::No,
    check_kind: None,
    ship_kind: None,
};

pub const SHIPS_NOTHING: Effect = Effect {
    check: May::Unsure,
    ..NEITHER
};

pub const UNKNOWN: Effect = Effect {
    ship: May::Unsure,
    ..SHIPS_NOTHING
};

const RUNS_NOTHING_ELSE: &[&str] = &[
    ":",
    "[",
    "[[",
    "arch",
    "basename",
    "break",
    "cat",
    "cd",
    "column",
    "comm",
    "continue",
    "cut",
    "date",
    "declare",
    "df",
    "dirname",
    "do",
    "done",
    "du",
    "echo",
    "esac",
    "exit",
    "export",
    "expr",
    "false",
    "fi",
    "file",
    "find",
    "findmnt",
    "fold",
    "for",
    "free",
    "getent",
    "grep",
    "head",
    "hostname",
    "id",
    "jq",
    "kill",
    "killall",
    "local",
    "locale",
    "ls",
    "lsblk",
    "lscpu",
    "lsof",
    "mkdir",
    "mktemp",
    "nl",
    "nvidia-smi",
    "paste",
    "pgrep",
    "pkill",
    "printenv",
    "printf",
    "ps",
    "pstree",
    "pwd",
    "read",
    "readlink",
    "realpath",
    "return",
    "rev",
    "rg",
    "rm",
    "seq",
    "set",
    "shift",
    "shuf",
    "sleep",
    "sort",
    "ss",
    "stat",
    "tac",
    "tail",
    "test",
    "touch",
    "tr",
    "true",
    "truncate",
    "type",
    "uname",
    "uniq",
    "unset",
    "uptime",
    "wait",
    "wc",
    "which",
    "whoami",
];

const LOOKS_AT_A_RESULT: &[&str] = &[
    "cmp",
    "diff",
    "hexdump",
    "journalctl",
    "md5sum",
    "od",
    "sha1sum",
    "sha256sum",
    "strings",
];

const RUNS_A_PROGRAM: &[&str] = &[
    "--compress-program",
    "--pre",
    "-exec",
    "-fls",
    "-fprint",
    "-ok",
];

const READS_GIT: &[&str] = &[
    "blame",
    "cat-file",
    "describe",
    "diff",
    "log",
    "ls-files",
    "ls-remote",
    "ls-tree",
    "merge-base",
    "reflog",
    "rev-list",
    "rev-parse",
    "shortlog",
    "show",
    "status",
];

const MAKES_GIT_RUN_A_PROGRAM: &[&str] = &["-c", "-O", "--ext-diff", "--open-files", "--output"];

const READS_A_FORGE: &[&str] = &["checks", "diff", "list", "status", "view"];

const READS_BY_TOOL: &[&str] = &["Read", "TaskOutput"];

const ONLY_READS: &[&str] = &[
    "mcp__claude-artifacts__describe_",
    "mcp__claude-artifacts__get_",
    "mcp__claude-artifacts__guide",
    "mcp__claude-artifacts__list_",
    "mcp__claude-artifacts__read_",
    "mcp__plugin_claude-platform_docs__",
];

static A_SED: LazyLock<Regex> = LazyLock::new(|| pattern(r"\bsed\b"));
static A_SED_THAT_PRINTS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r#"\bsed\s+(?:-[nEr]+\s+)*(?:'[0-9,$p;]+'|"[0-9,p;]+"|[0-9,p]+)(?:\s|$)"#)
});

fn pattern(text: &str) -> Regex {
    match Regex::new(text) {
        Ok(re) => re,
        Err(e) => panic!("invalid pattern for a command that only reads {text:?}: {e}"),
    }
}

fn hides_a_command(command: &str) -> bool {
    let substitutes = |text: &str| text.starts_with("$(") || text.starts_with('`');
    let in_a_document = command.contains("<<");
    let mut quote: Option<char> = None;
    let mut is_escaped = false;
    for (at, ch) in command.char_indices() {
        if is_escaped {
            is_escaped = false;
            continue;
        }
        match (quote, ch) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('\''), _) => {}
            (_, '\\') => is_escaped = true,
            (None, '\'' | '"') => quote = Some(ch),
            (Some('"'), _) if substitutes(&command[at..]) => return true,
            (None, _) if in_a_document && substitutes(&command[at..]) => return true,
            _ => {}
        }
    }
    in_a_document && quote.is_some()
}

fn only_prints_with_sed(command: &str) -> bool {
    A_SED.find_iter(command).count() == A_SED_THAT_PRINTS.find_iter(command).count()
}

fn starts_with_any(word: &str, starts: &[&str]) -> bool {
    starts.iter().any(|start| word.starts_with(start))
}

fn only_reads_git(words: &[String]) -> bool {
    git_subcommand(words).is_some_and(|sub| READS_GIT.contains(&sub))
        && !words
            .iter()
            .any(|word| starts_with_any(word, MAKES_GIT_RUN_A_PROGRAM))
}

fn only_reads_a_forge(words: &[String]) -> bool {
    words.get(1).is_some_and(|word| word == "search")
        || words
            .get(2)
            .is_some_and(|word| READS_A_FORGE.contains(&word.as_str()))
}

fn proven_by_running(known: Effect) -> Option<Effect> {
    let sure = |may: May| {
        if may == May::Yes { may } else { May::Unsure }
    };
    let is_a_deploy_by_name = known.ship_kind == Some(ShipKind::Deploy);
    let ship = if is_a_deploy_by_name {
        May::Unsure
    } else {
        sure(known.ship)
    };
    let found = Effect {
        ship,
        check: sure(known.check),
        ..known
    };
    [found.ship, found.check]
        .contains(&May::Yes)
        .then_some(found)
}

fn of_a_step(call: &Call, step: &Step) -> Effect {
    if let Some(found) = proven_by_running(super::git::checked_effect(call, step)) {
        return found;
    }
    let command = call.command.as_deref().unwrap_or_default();
    let words = &step.words;
    if hides_a_command(command)
        || words
            .iter()
            .any(|word| starts_with_any(word, RUNS_A_PROGRAM))
    {
        return UNKNOWN;
    }
    match program_name(words) {
        name if RUNS_NOTHING_ELSE.contains(&name) => NEITHER,
        name if LOOKS_AT_A_RESULT.contains(&name) => SHIPS_NOTHING,
        "sed" if only_prints_with_sed(command) => NEITHER,
        "git" if only_reads_git(words) => NEITHER,
        "gh" | "glab" if only_reads_a_forge(words) => SHIPS_NOTHING,
        _ => UNKNOWN,
    }
}

pub fn only_reads(tool_name: &str) -> bool {
    ONLY_READS.iter().any(|name| tool_name.starts_with(name))
}

fn of_a_tool(call: &Call) -> Effect {
    if only_reads(&call.tool_name) {
        return NEITHER;
    }
    let known = tool_effect(&call.tool_name, call.file_path.as_deref());
    if known == NEITHER || READS_BY_TOOL.contains(&call.tool_name.as_str()) {
        known
    } else {
        UNKNOWN
    }
}

#[cfg(test)]
#[path = "strict_tests.rs"]
mod tests;
