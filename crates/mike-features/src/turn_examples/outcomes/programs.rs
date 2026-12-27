use std::sync::LazyLock;

use regex::Regex;

use super::python;
use super::strict::{NEITHER, SHIPS_NOTHING};
use crate::dossier::turn_receipts::effect::{Effect, May, effect, program_name, tool_effect};
use crate::dossier::turn_receipts::steps::Step;
use crate::dossier::turn_receipts::{Call, EffectsOf};

pub const READ_CLOSELY: EffectsOf = EffectsOf {
    step: of_a_step,
    tool: of_a_tool,
};

const RUNS_ANOTHER: &[&str] = &["ionice", "nice", "setsid", "stdbuf"];

const MAKES_OR_SHOWS_FILES: &[&str] = &[
    "bat",
    "clear",
    "convert",
    "expr",
    "false",
    "fc-list",
    "ffmpeg",
    "findmnt",
    "fold",
    "free",
    "getent",
    "grim",
    "gunzip",
    "gzip",
    "hostname",
    "id",
    "killall",
    "less",
    "locale",
    "lsblk",
    "lscpu",
    "lsof",
    "magick",
    "montage",
    "nvidia-smi",
    "paste",
    "pdftoppm",
    "pdftotext",
    "pkill",
    "printenv",
    "pstree",
    "rev",
    "shift",
    "shuf",
    "ss",
    "tac",
    "tar",
    "tree",
    "truncate",
    "type",
    "uname",
    "unset",
    "unzip",
    "uptime",
    "wait",
    "whoami",
    "zcat",
    "zip",
];

const LOOKS_AT_A_RESULT: &[&str] = &[
    "cmp",
    "ffprobe",
    "hexdump",
    "identify",
    "journalctl",
    "md5sum",
    "od",
    "pdfinfo",
    "sha1sum",
    "sha256sum",
    "strings",
];

const READS_A_SERVICE: &[&str] = &[
    "cat",
    "is-active",
    "is-enabled",
    "is-failed",
    "list-timers",
    "list-unit-files",
    "list-units",
    "show",
    "status",
];

const ONLY_READS: &[&str] = &[
    "mcp__claude-artifacts__describe_",
    "mcp__claude-artifacts__get_",
    "mcp__claude-artifacts__guide",
    "mcp__claude-artifacts__list_",
    "mcp__claude-artifacts__read_",
    "mcp__plugin_claude-platform_docs__",
];

const SENDS_IN_FULL: &[&str] = &[
    "--data",
    "--form",
    "--json",
    "--post",
    "--request",
    "--upload-file",
];

const SENDS_IN_SHORT: [char; 5] = ['F', 'K', 'T', 'X', 'd'];

static MAY_START_A_RELEASE: LazyLock<Regex> =
    LazyLock::new(
        || match Regex::new(r"(?i)deploy|release|publish|hook|trigger|ship") {
            Ok(re) => re,
            Err(e) => panic!("invalid pattern for an address that starts a release: {e}"),
        },
    );

fn is_open(effect: Effect) -> bool {
    effect.check == May::Unsure && effect.ship == May::Unsure
}

fn is_an_argument(word: &str) -> bool {
    word.starts_with(['-', '_']) || word.starts_with(|c: char| c.is_ascii_digit())
}

fn run_by(step: &Step) -> Option<Step> {
    if !RUNS_ANOTHER.contains(&program_name(&step.words)) {
        return None;
    }
    let from = step.words.iter().skip(1).position(|w| !is_an_argument(w))? + 1;
    Some(Step {
        words: step.words[from..].to_vec(),
        ..step.clone()
    })
}

fn may_run_or_send(word: &str) -> bool {
    ["exec", "command", "program", "://"]
        .iter()
        .any(|part| word.contains(part))
        || word == "-I"
}

fn sends_something(words: &[String]) -> bool {
    words.iter().any(|word| {
        SENDS_IN_FULL.iter().any(|flag| word.starts_with(flag))
            || (word.starts_with('-') && !word.starts_with("--") && word.contains(SENDS_IN_SHORT))
    })
}

fn only_asks_a_service(words: &[String]) -> bool {
    let asked = words.iter().skip(1).find(|word| !word.starts_with('-'));
    asked.is_some_and(|asked| READS_A_SERVICE.contains(&asked.as_str()))
}

fn of_a_step(call: &Call, step: &Step) -> Effect {
    let known = effect(step);
    if !is_open(known) {
        return known;
    }
    if let Some(inner) = run_by(step) {
        return of_a_step(call, &inner);
    }
    let command = call.command.as_deref().unwrap_or_default();
    let words = &step.words;
    let stays_here = !words.iter().any(|word| may_run_or_send(word));
    match program_name(words) {
        name if MAKES_OR_SHOWS_FILES.contains(&name) && stays_here => NEITHER,
        name if LOOKS_AT_A_RESULT.contains(&name) && stays_here => SHIPS_NOTHING,
        "curl" | "wget" if !sends_something(words) && !MAY_START_A_RELEASE.is_match(command) => {
            SHIPS_NOTHING
        }
        "systemctl" if only_asks_a_service(words) => SHIPS_NOTHING,
        "python" | "python3" if python::only_computes(command, words) => SHIPS_NOTHING,
        _ => known,
    }
}

fn of_a_tool(call: &Call) -> Effect {
    let known = tool_effect(&call.tool_name, call.file_path.as_deref());
    let only_reads = ONLY_READS
        .iter()
        .any(|name| call.tool_name.starts_with(name));
    if is_open(known) && only_reads {
        return NEITHER;
    }
    known
}

#[cfg(test)]
#[path = "programs_tests.rs"]
mod tests;
