use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::logs::LogLine;
use super::logs_template::{event, one_text, parts};

pub(crate) type Key = (String, String);
pub(crate) type Groups<'a> = BTreeMap<Key, Vec<&'a LogLine>>;

const REGISTRY: &str = "/registry/src/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) event: String,
    pub(crate) site: Option<String>,
}

fn route_of(path: &str) -> String {
    path.split('/')
        .map(|part| {
            if part.contains(|c: char| c.is_ascii_digit()) {
                ":id"
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn failed_response(line: &LogLine, logged: &Value) -> Option<String> {
    if line.target != "tower_http::trace::on_failure" {
        return None;
    }
    let text = |pointer: &str| logged.pointer(pointer).and_then(Value::as_str);
    Some(format!(
        "{}: {} {} {}",
        line.message,
        text("/span/method").unwrap_or(""),
        route_of(text("/span/path")?),
        text("/fields/classification").unwrap_or("")
    ))
}

fn site_of(logged: &Value) -> Option<String> {
    let file = logged.get("filename")?.as_str()?;
    let number = logged.get("line_number")?.as_u64()?;
    let file = match file.split_once(REGISTRY) {
        Some((_, in_index)) => in_index.split_once('/').map_or(in_index, |(_, file)| file),
        None => file,
    };
    Some(format!("{file}:{number}"))
}

impl Identity {
    pub(crate) fn of(line: &LogLine) -> Self {
        let logged: Value = serde_json::from_str(&line.raw).unwrap_or(Value::Null);
        if let Some(event) = failed_response(line, &logged) {
            return Self { event, site: None };
        }
        Self {
            event: event(&line.message, &logged["fields"]),
            site: site_of(&logged),
        }
    }
}

pub(crate) fn grouped<'a>(lines: impl Iterator<Item = &'a LogLine>) -> Groups<'a> {
    let seen: Vec<(Identity, &LogLine)> = lines.map(|line| (Identity::of(line), line)).collect();
    let mut said: BTreeMap<(&str, &str, &str), BTreeSet<&str>> = BTreeMap::new();
    for (known, line) in &seen {
        if let Some(site) = &known.site {
            let (words, failure) = parts(&known.event);
            said.entry((line.target.as_str(), site.as_str(), failure))
                .or_default()
                .insert(words);
        }
    }
    let one: BTreeMap<(&str, &str, &str), String> = said
        .into_iter()
        .filter_map(|(statement, words)| Some((statement, one_text(&words)?)))
        .collect();
    let mut groups = Groups::new();
    for (known, line) in &seen {
        let (_, failure) = parts(&known.event);
        let shared = known
            .site
            .as_deref()
            .and_then(|site| one.get(&(line.target.as_str(), site, failure)));
        let event = shared.map_or_else(|| known.event.clone(), |words| format!("{words}{failure}"));
        groups
            .entry((line.target.clone(), event))
            .or_default()
            .push(line);
    }
    groups
}

#[cfg(test)]
#[path = "logs_identity_tests.rs"]
mod tests;
