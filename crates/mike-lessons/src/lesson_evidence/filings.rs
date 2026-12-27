use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};

use super::sync::rows;
use crate::lesson_proposer::relate_pick::LESSON_CHARS;
use crate::store::persistence::{PersistError, PersistHandle};

pub const RULE: &str = "rule";
pub const SKILL: &str = "skill";
pub const AGENT: &str = "agent";
pub const MEMORY: &str = "memory";

const WHOLE_FILE: &str = "Write";
const MIN_CHARS: usize = 40;
const WORKTREES: &str = "/.claude/worktrees/";
const NOT_IN_USE: [&str; 4] = ["/tmp/", "/scratchpad/", "/fixtures/", "/artifacts/"];
const NOT_PROSE: [&str; 5] = ["#", "|", "```", "---", "<"];

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct GuidanceEdit {
    pub id: i64,
    pub tool: String,
    pub path: String,
    pub session_id: i64,
    pub group_key: String,
    pub at: DateTime<Utc>,
    pub before: String,
    pub after: String,
    pub proposed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Filed {
    pub home: &'static str,
    pub file: String,
    pub text: String,
    pub alone: bool,
    pub edit: i64,
    pub session_id: i64,
    pub group_key: String,
    pub at: DateTime<Utc>,
}

impl Filed {
    fn by(edit: &GuidanceEdit, home: &'static str, text: String, alone: bool) -> Self {
        Self {
            home,
            file: file_of(&edit.path),
            text,
            alone,
            edit: edit.id,
            session_id: edit.session_id,
            group_key: edit.group_key.clone(),
            at: edit.at,
        }
    }
}

pub fn home_of(path: &str) -> Option<&'static str> {
    if NOT_IN_USE.iter().any(|part| path.contains(part)) {
        return None;
    }
    let (folder, name) = path.rsplit_once('/')?;
    match name {
        "SKILL.md" => Some(SKILL),
        "MEMORY.md" => None,
        "CLAUDE.md" | "AGENTS.md" => Some(RULE),
        _ if folder.ends_with("/.claude/rules") => Some(RULE),
        _ if folder.ends_with("/agents") => Some(AGENT),
        _ if folder.ends_with("/memory") => Some(MEMORY),
        _ => None,
    }
}

fn file_of(path: &str) -> String {
    let Some((checkout, inside)) = path.split_once(WORKTREES) else {
        return path.to_owned();
    };
    let file = inside.split_once('/').map_or(inside, |(_, file)| file);
    format!("{checkout}/{file}")
}

fn without_marker(line: &str) -> Option<&str> {
    let bullet = ["- ", "* ", "+ "]
        .into_iter()
        .find_map(|marker| line.strip_prefix(marker));
    let numbered = || {
        let (number, rest) = line.split_once(". ")?;
        let is_number = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
        is_number.then_some(rest)
    };
    bullet.or_else(numbered).map(str::trim_start)
}

pub fn passages(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut is_open = false;
    for line in text.lines().map(str::trim) {
        let item = without_marker(line);
        let stands_alone = NOT_PROSE.iter().any(|mark| line.starts_with(mark));
        let words = item.unwrap_or(line);
        let continues = is_open && item.is_none() && !stands_alone && !line.is_empty();
        if continues {
            if let Some(last) = found.last_mut() {
                last.push(' ');
                last.push_str(words);
            }
        } else if !words.is_empty() {
            found.push(words.to_owned());
        }
        is_open = !line.is_empty() && !stands_alone;
    }
    found
}

fn plain(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn by_words(text: &str) -> BTreeMap<String, String> {
    passages(text)
        .into_iter()
        .map(|passage| (plain(&passage), passage))
        .filter(|(words, _)| !words.is_empty())
        .collect()
}

pub fn is_one_statement(text: &str) -> bool {
    let chars = text.chars().count();
    (MIN_CHARS..=LESSON_CHARS).contains(&chars)
        && !NOT_PROSE.iter().any(|mark| text.starts_with(mark))
}

pub fn still_filed(edits: &[GuidanceEdit]) -> Vec<Filed> {
    let mut kept: BTreeMap<(String, String), Filed> = BTreeMap::new();
    for edit in edits {
        let Some(home) = home_of(&edit.path) else {
            continue;
        };
        let file = file_of(&edit.path);
        let after = by_words(&edit.after);
        if edit.tool == WHOLE_FILE {
            kept.retain(|(words, in_file), _| *in_file != file || after.contains_key(words));
            continue;
        }
        let before = by_words(&edit.before);
        let lost: Vec<&String> = before.keys().filter(|w| !after.contains_key(*w)).collect();
        for words in &lost {
            kept.remove(&((*words).clone(), file.clone()));
        }
        if edit.proposed {
            continue;
        }
        let added: Vec<(&String, &String)> = after
            .iter()
            .filter(|(words, _)| !before.contains_key(*words))
            .collect();
        let alone = lost.is_empty() && added.len() == 1;
        for (words, text) in added.into_iter().filter(|(_, text)| is_one_statement(text)) {
            kept.entry((words.clone(), file.clone()))
                .or_insert_with(|| Filed::by(edit, home, text.clone(), alone));
        }
    }
    in_one_home(kept)
}

fn in_one_home(kept: BTreeMap<(String, String), Filed>) -> Vec<Filed> {
    let mut homes: BTreeMap<String, Vec<Filed>> = BTreeMap::new();
    for ((words, _), filed) in kept {
        homes.entry(words).or_default().push(filed);
    }
    let mut found: Vec<Filed> = homes
        .into_values()
        .filter(|filed| filed.iter().map(|f| f.home).collect::<BTreeSet<_>>().len() == 1)
        .filter_map(|filed| filed.into_iter().min_by_key(|f| (f.at, f.edit)))
        .collect();
    found.sort_by_key(|f| (f.at, f.edit));
    found
}

fn description_in(text: &str) -> Option<&str> {
    let line = text
        .lines()
        .find_map(|line| line.strip_prefix("description:"))?;
    Some(line.trim().trim_matches(['"', '\'']).trim())
}

pub fn agents_described(edits: &[GuidanceEdit]) -> Vec<Filed> {
    let mut newest: BTreeMap<String, Filed> = BTreeMap::new();
    let of_agents = edits.iter().filter(|e| home_of(&e.path) == Some(AGENT));
    for edit in of_agents {
        let Some(text) = description_in(&edit.after) else {
            continue;
        };
        let file = file_of(&edit.path);
        let is_known = newest.get(&file).is_some_and(|filed| filed.text == text);
        if is_known || description_in(&edit.before) == Some(text) {
            continue;
        }
        newest.remove(&file);
        if is_one_statement(text) && !edit.proposed {
            newest.insert(file, Filed::by(edit, AGENT, text.to_owned(), true));
        }
    }
    let mut once: BTreeMap<String, Filed> = BTreeMap::new();
    for filed in newest.into_values() {
        let first = once
            .entry(plain(&filed.text))
            .or_insert_with(|| filed.clone());
        if (filed.at, filed.edit) < (first.at, first.edit) {
            *first = filed;
        }
    }
    once.into_values().collect()
}

pub async fn edits(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<GuidanceEdit>, PersistError> {
    rows(persist, include_str!("sql/guidance_edits.sql"), since).await
}

#[cfg(test)]
#[path = "filings_tests.rs"]
mod tests;
