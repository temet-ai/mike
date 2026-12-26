use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use chrono::{DateTime, Utc};

use super::assessment::{FileRef, Key, MAX_NEW};
use super::lesson::Lesson;
use super::text::{chars, ids, shortened};

pub const MAX_VERDICTS: usize = 300;
pub const FILES_ROOM: usize = 1_000;
const LESSON_CHARS: usize = 1_500;
const REPEAT_CHARS: usize = 600;
const REPEATS: usize = 2;
const RATIONALE_CHARS: usize = 300;
const RATIONALES: usize = 3;
const QUOTE_CHARS: usize = 200;
const HASH_CHARS: usize = 8;
const LABELS: [&str; 5] = [
    "came_back",
    "corrected_anyway",
    "used",
    "ignored",
    "not_applicable",
];

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Verdict {
    pub item_id: i64,
    pub judged_at: DateTime<Utc>,
    pub lesson_id: i64,
    pub label: String,
    pub rationale: String,
    pub quote: String,
    pub disputes: bool,
    pub of_current_text: bool,
    pub revised: bool,
    pub waiting: i64,
}

impl Verdict {
    pub fn key(&self) -> Key {
        Key {
            judged_at: self.judged_at,
            item_id: self.item_id,
        }
    }

    pub fn disputes_current_text(&self) -> bool {
        self.disputes && self.of_current_text
    }
}

#[derive(Debug, Clone, Default)]
pub struct Material {
    pub verdicts: Vec<Verdict>,
    pub lessons: HashMap<i64, Lesson>,
    pub repeats: Vec<(i64, i64)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Batch {
    pub verdicts: usize,
    pub open: BTreeSet<i64>,
    pub given: BTreeSet<i64>,
    pub text: String,
    pub cut: bool,
}

impl Material {
    pub fn batch(&self, room: usize) -> Batch {
        let most = self.verdicts.len().min(MAX_VERDICTS);
        let mut fitting = Batch::default();
        for count in 1..=most {
            let batch = self.first(count);
            if chars(&batch.text) > 2 * room && count > 1 {
                break;
            }
            let fits = chars(&batch.text) <= room && batch.open.len() <= MAX_NEW;
            if fits || count == 1 {
                fitting = batch;
            }
        }
        fitting.cut = fitting.verdicts < self.waiting();
        fitting
    }

    pub fn repeats_of(&self, id: i64) -> impl Iterator<Item = &Lesson> {
        self.repeats
            .iter()
            .filter_map(move |(older, newer)| match id {
                id if id == *older => Some(newer),
                id if id == *newer => Some(older),
                _ => None,
            })
            .filter_map(|other| self.lessons.get(other))
            .filter(|other| other.active)
    }

    pub fn newest_dispute(&self, batch: &Batch, lesson: i64) -> Option<&Verdict> {
        self.verdicts[..batch.verdicts]
            .iter()
            .filter(|v| v.lesson_id == lesson && v.disputes_current_text())
            .max_by_key(|v| v.key())
    }

    pub fn waiting(&self) -> usize {
        self.verdicts
            .first()
            .and_then(|v| usize::try_from(v.waiting).ok())
            .unwrap_or(0)
            .max(self.verdicts.len())
    }

    pub fn key_after(&self, batch: &Batch) -> Option<Key> {
        self.verdicts[..batch.verdicts]
            .iter()
            .map(Verdict::key)
            .max()
    }

    fn first(&self, count: usize) -> Batch {
        let mut by_lesson: BTreeMap<i64, Vec<&Verdict>> = BTreeMap::new();
        for verdict in &self.verdicts[..count] {
            by_lesson
                .entry(verdict.lesson_id)
                .or_default()
                .push(verdict);
        }
        let mut open = BTreeSet::new();
        let (mut asked, mut settled) = (String::new(), String::new());
        for (id, verdicts) in &by_lesson {
            let lesson = self.lessons.get(id);
            match lesson.filter(|lesson| !lesson.settled(verdicts)) {
                Some(lesson) => {
                    open.insert(*id);
                    asked.push_str(&lesson_block(lesson, verdicts));
                    for other in self.repeats_of(*id).take(REPEATS) {
                        asked.push_str(&repeat_line(lesson, other));
                    }
                }
                None => settled.push_str(&settled_line(*id, lesson, verdicts)),
            }
        }
        Batch {
            verdicts: count,
            open,
            given: by_lesson.into_keys().collect(),
            text: format!("Lessons to decide:\n{asked}Settled lessons:\n{settled}"),
            cut: false,
        }
    }
}

fn grouped(verdicts: &[&Verdict]) -> String {
    let mut groups: Vec<String> = Vec::new();
    for label in LABELS {
        let of_label: Vec<i64> = verdicts
            .iter()
            .filter(|v| v.label == label)
            .map(|v| v.item_id)
            .collect();
        if !of_label.is_empty() {
            groups.push(format!("{label} {}", ids(&of_label)));
        }
    }
    let mut mark = |name: &str, wanted: fn(&Verdict) -> bool| {
        let marked: Vec<i64> = verdicts
            .iter()
            .filter(|v| wanted(v))
            .map(|v| v.item_id)
            .collect();
        if !marked.is_empty() {
            groups.push(format!("{name} {}", ids(&marked)));
        }
    };
    mark("judged again", |v| v.revised);
    mark("on an earlier text", |v| !v.of_current_text);
    groups.join("; ")
}

fn settled_line(id: i64, lesson: Option<&Lesson>, verdicts: &[&Verdict]) -> String {
    let state = match lesson {
        Some(lesson) if lesson.active => "kept",
        _ => "no longer in use",
    };
    format!("L{id} {state}: {}\n", grouped(verdicts))
}

fn repeat_line(lesson: &Lesson, other: &Lesson) -> String {
    let allowed = lesson.may_join(other).map_or_else(
        |why| format!("may not be joined: {why}"),
        |()| "may be joined".to_owned(),
    );
    format!(
        "States the same rule as L{} (used in {} of {} sessions; {allowed}): {}\n",
        other.id,
        other.counts.used,
        other.counts.judged,
        shortened(&other.text, REPEAT_CHARS)
    )
}

fn lesson_block(lesson: &Lesson, verdicts: &[&Verdict]) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "L{} r{}: {}",
        lesson.id,
        lesson.revision,
        shortened(&lesson.text, LESSON_CHARS)
    );
    let _ = writeln!(
        out,
        "14 days, by session: {}; followed and then corrected on it {}; {}",
        lesson.counts,
        lesson.disputed,
        lesson.allowed()
    );
    if let Some(old) = &lesson.replaces {
        let then = old
            .counts
            .map_or_else(|| "no counts kept".to_owned(), |counts| counts.to_string());
        let _ = writeln!(
            out,
            "Reworded from L{} ({then}): {}",
            old.id,
            shortened(&old.text, LESSON_CHARS)
        );
    }
    let _ = writeln!(out, "New verdicts: {}", grouped(verdicts));
    for verdict in telling(verdicts) {
        let _ = writeln!(
            out,
            "- {} {}: {}{}",
            verdict.item_id,
            verdict.label,
            shortened(&verdict.rationale, RATIONALE_CHARS),
            quoted(verdict)
        );
    }
    out
}

fn telling<'a>(verdicts: &[&'a Verdict]) -> Vec<&'a Verdict> {
    let mut chosen: Vec<&'a Verdict> = verdicts
        .iter()
        .copied()
        .filter(|v| !v.rationale.trim().is_empty())
        .collect();
    chosen.sort_by_key(|v| {
        let rank = LABELS.iter().position(|label| *label == v.label);
        (rank.unwrap_or(LABELS.len()), std::cmp::Reverse(v.key()))
    });
    let disputed = chosen.first().is_some_and(|v| v.disputes);
    let hidden_use = chosen
        .iter()
        .position(|v| v.label == "used")
        .filter(|at| disputed && *at >= RATIONALES);
    if let Some(at) = hidden_use {
        chosen.swap(RATIONALES - 1, at);
    }
    chosen.truncate(RATIONALES);
    chosen
}

fn quoted(verdict: &Verdict) -> String {
    if verdict.disputes && !verdict.quote.trim().is_empty() {
        format!(" Quote: {}", shortened(&verdict.quote, QUOTE_CHARS))
    } else {
        String::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct InstructionFile {
    pub path: String,
    pub hash: String,
    pub places: String,
}

fn rank(path: &str) -> u8 {
    if path.starts_with(".claude/agents/") {
        2
    } else {
        u8::from(path.starts_with(".claude/"))
    }
}

pub fn files_section(files: &[InstructionFile], before: &[FileRef]) -> (String, Vec<FileRef>) {
    let mut lines: Vec<((bool, u8), String, FileRef)> = files
        .iter()
        .map(|file| {
            let hash: String = file.hash.chars().take(HASH_CHARS).collect();
            let changed = before
                .iter()
                .any(|earlier| earlier.path == file.path && earlier.hash != hash)
                && !before
                    .iter()
                    .any(|earlier| earlier.path == file.path && earlier.hash == hash);
            let mark = if changed { " changed" } else { "" };
            let line = format!("{} {hash} {}{mark}\n", file.path, file.places);
            (
                (!changed, rank(&file.path)),
                line,
                FileRef {
                    path: file.path.clone(),
                    hash,
                },
            )
        })
        .collect();
    lines.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let (mut text, mut kept) = (String::new(), Vec::new());
    for (_, line, file) in lines {
        if chars(&text) + chars(&line) <= FILES_ROOM {
            text.push_str(&line);
            kept.push(file);
        }
    }
    (text, kept)
}

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;
