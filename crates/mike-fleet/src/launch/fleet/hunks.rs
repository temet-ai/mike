use std::collections::{BTreeMap, BTreeSet};

use crate::llm::decisions::text::{head_chars, tail_chars};

const LEAST_PER_FILE: usize = 240;
const WORD_CHARS: usize = 4;
const GENERATED: [&str; 9] = [
    "Cargo.lock",
    "pnpm-lock.yaml",
    "package-lock.json",
    "uv.lock",
    ".snap",
    ".min.js",
    "/dist/",
    "/generated/",
    ".sqlx/",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub path: String,
    pub text: String,
    pub changed: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    pub text: String,
    pub left_out: Vec<String>,
    pub covered: f64,
}

pub fn is_generated(path: &str) -> bool {
    GENERATED
        .iter()
        .any(|mark| path.ends_with(mark) || path.contains(mark))
}

fn is_change(line: &str) -> bool {
    (line.starts_with('+') && !line.starts_with("+++"))
        || (line.starts_with('-') && !line.starts_with("---"))
}

pub fn hunks(patch: &str) -> Vec<Hunk> {
    let mut out: Vec<Hunk> = Vec::new();
    let mut path: Option<String> = None;
    let mut in_hunk = false;
    for line in patch.lines() {
        if let Some(rest) = line.strip_prefix("diff --git a/") {
            path = rest.split_once(" b/").map(|(_, new)| new.to_owned());
            in_hunk = false;
            continue;
        }
        let Some(path) = &path else {
            continue;
        };
        if line.starts_with("@@") || line.starts_with("Binary files ") {
            in_hunk = true;
            out.push(Hunk {
                path: path.clone(),
                text: String::new(),
                changed: usize::from(!line.starts_with("@@")),
            });
        }
        if let Some(hunk) = out.last_mut().filter(|_| in_hunk) {
            hunk.text.push_str(line);
            hunk.text.push('\n');
            hunk.changed += usize::from(is_change(line));
        }
    }
    out
}

pub fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| word.chars().count() >= WORD_CHARS)
        .map(str::to_lowercase)
        .collect()
}

fn rank(hunk: &Hunk, wanted: &BTreeSet<String>) -> (bool, usize, usize) {
    let named = words(&hunk.text).intersection(wanted).count();
    (!is_generated(&hunk.path), named, hunk.changed)
}

fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let tail = most / 3;
    format!(
        "{}\n... hunk cut here ...\n{}",
        head_chars(text, most - tail),
        tail_chars(text, tail)
    )
}

fn order(all: &[Hunk], wanted: &BTreeSet<String>) -> Vec<usize> {
    let mut ranked: Vec<usize> = (0..all.len()).collect();
    ranked.sort_by_cached_key(|at| std::cmp::Reverse((rank(&all[*at], wanted), *at)));
    let mut seen = BTreeSet::new();
    let (first, rest): (Vec<usize>, Vec<usize>) = ranked
        .into_iter()
        .partition(|at| seen.insert(all[*at].path.clone()));
    first.into_iter().chain(rest).collect()
}

fn covered(all: &[Hunk], shown: &BTreeSet<usize>) -> f64 {
    let written = || {
        all.iter()
            .enumerate()
            .filter(|(_, h)| !is_generated(&h.path))
    };
    let whole: usize = written().map(|(_, h)| h.changed).sum();
    let seen: usize = written()
        .filter(|(at, _)| shown.contains(at))
        .map(|(_, h)| h.changed)
        .sum();
    if whole == 0 {
        1.0
    } else {
        seen as f64 / whole as f64
    }
}

pub fn shown(patches: &[String], wanted: &BTreeSet<String>, most: usize) -> Shown {
    let all: Vec<Hunk> = patches.iter().flat_map(|patch| hunks(patch)).collect();
    let files: BTreeSet<&str> = all.iter().map(|h| h.path.as_str()).collect();
    let share = (most / files.len().max(1)).max(LEAST_PER_FILE);
    let mut left = most;
    let mut kept: BTreeMap<usize, String> = BTreeMap::new();
    for (place, at) in order(&all, wanted).into_iter().enumerate() {
        let room = if place < files.len() {
            share.min(left)
        } else {
            left
        };
        if room < LEAST_PER_FILE.min(most) {
            continue;
        }
        let text = cut(&all[at].text, room);
        left = left.saturating_sub(text.chars().count());
        kept.insert(at, text);
    }
    let shown: BTreeSet<usize> = kept.keys().copied().collect();
    let shown_paths: BTreeSet<&str> = shown.iter().map(|at| all[*at].path.as_str()).collect();
    let mut text = String::new();
    let mut path = "";
    for (at, part) in &kept {
        if all[*at].path != path {
            path = &all[*at].path;
            text.push_str(&format!("--- {path}\n"));
        }
        text.push_str(part);
    }
    Shown {
        text,
        left_out: files
            .iter()
            .filter(|path| !shown_paths.contains(*path))
            .map(|path| (*path).to_owned())
            .collect(),
        covered: covered(&all, &shown),
    }
}

#[cfg(test)]
#[path = "hunks_tests.rs"]
mod tests;
