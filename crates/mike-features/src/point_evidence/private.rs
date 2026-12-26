use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use crate::wire::shell_commands::simple_commands;

pub const TAKEN_OUT: &str = "[taken out]";
const COMMANDS: [&str; 4] = ["command", "commands", "cmd", "shell_command"];

static WHOLE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|\z)",
        r"|\b(?:sk|pk|rk)[-_][A-Za-z0-9_-]{16,}",
        r"|\bgh[pousr]_[A-Za-z0-9]{20,}",
        r"|\bgithub_pat_[A-Za-z0-9_]{20,}",
        r"|\bglpat-[A-Za-z0-9_-]{16,}",
        r"|\bxox[a-z]-[A-Za-z0-9-]{10,}",
        r"|\bAKIA[0-9A-Z]{16}",
        r"|\bAIza[0-9A-Za-z_-]{30,}",
        r"|\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]+",
    ))
    .ok()
});

static NAMED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(\bbearer\s+|\bauthorization:\s*basic\s+",
        r#"|[a-z0-9_-]*(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|credentials?)["']?\s*[:=]\s*["']?)"#,
        r#"[^\s"',;\[]{8,}"#,
    ))
    .ok()
});

static IN_AN_ADDRESS: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)(\b[a-z][a-z0-9+.-]*://[^/\s:@]*:)[^\s/@]+@").ok());

static NAMES_A_SECRET: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)(password|passwd|secret|token|api_?key|access_?key|credential)$").ok()
});

fn without_secrets(text: &str) -> Option<String> {
    let (Some(whole), Some(named), Some(in_an_address)) =
        (WHOLE.as_ref(), NAMED.as_ref(), IN_AN_ADDRESS.as_ref())
    else {
        return Some(TAKEN_OUT.to_owned());
    };
    let clean = whole.replace_all(text, TAKEN_OUT);
    let clean = named.replace_all(&clean, "${1}[taken out]");
    let clean = in_an_address.replace_all(&clean, "${1}[taken out]@");
    (clean != text).then(|| clean.into_owned())
}

fn names_a_secret(name: &str) -> bool {
    NAMES_A_SECRET
        .as_ref()
        .is_none_or(|names| names.is_match(name))
}

fn is_a_plain_word(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_lowercase())
        && word.chars().all(|c| c.is_ascii_lowercase() || c == '-')
}

fn program_of(words: &[String]) -> Option<String> {
    let mut words = words
        .iter()
        .skip_while(|word| word.contains('=') && !word.starts_with('-'));
    let program = words.next()?.rsplit('/').next()?.to_owned();
    match words.next().filter(|word| is_a_plain_word(word)) {
        Some(verb) => Some(format!("{program} {verb}")),
        None => Some(program),
    }
}

pub fn programs(command: &str) -> String {
    let named: Vec<String> = simple_commands(command)
        .iter()
        .filter_map(|words| program_of(words))
        .collect();
    if named.is_empty() {
        TAKEN_OUT.to_owned()
    } else {
        named.join(", ")
    }
}

fn clean_command(value: &mut Value) {
    match value {
        Value::String(command) => *command = programs(command),
        Value::Array(commands) => commands.iter_mut().for_each(clean_command),
        _ => *value = Value::String(TAKEN_OUT.to_owned()),
    }
}

fn clean_field(name: &str, value: &mut Value) -> bool {
    if value.is_null() {
        return false;
    }
    if COMMANDS.contains(&name) {
        clean_command(value);
        return true;
    }
    if value.is_string() && names_a_secret(name) {
        *value = Value::String(TAKEN_OUT.to_owned());
        return true;
    }
    clean(value)
}

fn clean(value: &mut Value) -> bool {
    match value {
        Value::String(text) => match without_secrets(text) {
            Some(shown) => {
                *text = shown;
                true
            }
            None => false,
        },
        // The caller needs one flag, but every nested value must be redacted.
        Value::Array(values) => {
            let mut changed = false;
            for item in values {
                changed |= clean(item);
            }
            changed
        }
        Value::Object(fields) => {
            let mut changed = false;
            for (name, item) in fields {
                changed |= clean_field(name, item);
            }
            changed
        }
        _ => false,
    }
}

pub fn clean_facts(facts: &mut Map<String, Value>) -> Vec<String> {
    facts
        .iter_mut()
        .filter_map(|(name, value)| clean_field(name, value).then(|| name.clone()))
        .collect()
}
