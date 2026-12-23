use chrono::{DateTime, Duration, Utc};

use crate::wire::manifest::sha256_hex;
use crate::wire::system_reminder::{Producer, block};

use super::resolve::{Pick, Resolution};
use super::snapshot::{ProjectThreads, ThreadEntry};

pub const KEEPER_SOURCE: &str = Producer::MemoryKeeper.source();
pub const KEEPER_MARKER_OPEN: &str = "[keeper:";
const HASH_CHARS: usize = 12;
const SUMMARY_CHARS: usize = 120;
const STALE_AFTER_HOURS: i64 = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub text: String,
    pub hash: String,
}

pub fn card_text(entry: &ThreadEntry, now: DateTime<Utc>) -> &str {
    let stale = entry
        .state_at
        .is_some_and(|at| now.signed_duration_since(at) > Duration::hours(STALE_AFTER_HOURS));
    match (&entry.stale_text, stale) {
        (Some(text), true) => text,
        _ => &entry.text,
    }
}

pub fn render(
    threads: &ProjectThreads,
    resolution: &Resolution,
    now: DateTime<Utc>,
) -> Option<Block> {
    let body = match resolution {
        Resolution::One(pick) => card_text(threads.entry(&pick.slug)?, now).to_owned(),
        Resolution::Several(picks) => several(threads, picks),
        Resolution::None => return None,
    };
    let hash = short_hash(&body);
    let text = block(
        Producer::MemoryKeeper,
        &format!("{KEEPER_MARKER_OPEN}{hash}]\n{body}"),
    );
    Some(Block { text, hash })
}

fn several(threads: &ProjectThreads, picks: &[Pick]) -> String {
    let mut lines = vec!["Open work threads this prompt may refer to:".to_owned()];
    for pick in picks {
        let Some(entry) = threads.entry(&pick.slug) else {
            continue;
        };
        lines.push(thread_line(entry));
    }
    lines.push("Each thread's full state: work_thread_get <slug>.".to_owned());
    lines.join("\n")
}

pub fn thread_line(entry: &ThreadEntry) -> String {
    let facts = &entry.facts;
    let summary = summary(&facts.goal, &facts.title);
    format!(
        "- {} ({}): {summary} [thread:{}]",
        facts.slug, facts.status, facts.slug
    )
}

fn summary(goal: &str, title: &str) -> String {
    let source = if goal.trim().is_empty() { title } else { goal };
    let flat = source.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= SUMMARY_CHARS {
        return flat;
    }
    let cut: String = flat.chars().take(SUMMARY_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

pub fn short_hash(body: &str) -> String {
    sha256_hex(body.as_bytes())
        .chars()
        .take(HASH_CHARS)
        .collect()
}

#[cfg(test)]
#[path = "block_tests.rs"]
mod tests;
