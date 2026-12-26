use std::collections::BTreeSet;
use std::sync::LazyLock;

use crate::lesson_cache::LessonSnapshot;
use crate::lesson_proposer::purpose::words;
use crate::store::persistence::lessons::LessonRow;
use crate::wire::system_reminder::{Producer, block};
use mike_base::bounded_map::BoundedMap;

const NEAREST: usize = 3;
const NAME_CHARS: usize = 120;
const SHARED_START_CHARS: usize = 4;
const TOLD_CAPACITY: usize = 4_096;
const NOT_RECALLED: [&str; 2] = ["shared:", "verifier:"];

static TOLD: LazyLock<BoundedMap<(String, String), ()>> =
    LazyLock::new(|| BoundedMap::new(TOLD_CAPACITY));

#[derive(Debug, Default)]
pub struct Untold {
    topics: Vec<String>,
    lines: Vec<String>,
    named: Vec<Vec<String>>,
}

impl Untold {
    pub fn of(
        snapshot: &LessonSnapshot,
        project: Option<i64>,
        session: &str,
        unknown: &[String],
    ) -> Self {
        let topics: Vec<String> = unknown
            .iter()
            .filter(|topic| fits_on_a_line(topic) && !was_told(session, topic))
            .cloned()
            .collect();
        if topics.is_empty() {
            return Self::default();
        }
        let names = names_with_lessons(snapshot, project);
        let near: Vec<Vec<&str>> = topics.iter().map(|t| nearest(t, &names)).collect();
        let lines = topics
            .iter()
            .zip(&near)
            .map(|(topic, near)| line(topic, near))
            .collect();
        let named = near
            .into_iter()
            .map(|names| names.into_iter().map(str::to_owned).collect())
            .collect();
        Self {
            topics,
            lines,
            named,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn before(&self, lessons: Option<String>) -> Option<String> {
        let told = (!self.is_empty()).then(|| block(Producer::Recall, &self.lines.join("\n")));
        match (told, lessons) {
            (Some(told), Some(lessons)) => Some(format!("{told}\n{lessons}")),
            (told, lessons) => told.or(lessons),
        }
    }

    pub fn told(self, session: &str) -> Vec<String> {
        for topic in &self.topics {
            TOLD.insert((session.to_owned(), topic.clone()), ());
        }
        if let ([topic], [names]) = (self.topics.as_slice(), self.named.as_slice()) {
            super::retry::told(session, topic, names, std::time::Instant::now());
        }
        self.topics
    }
}

pub(super) fn without_rows(typed: &[String], rows: &[LessonRow]) -> Vec<String> {
    typed
        .iter()
        .filter(|topic| !has_rows(topic, rows))
        .cloned()
        .collect()
}

pub(super) fn has_rows(topic: &str, rows: &[LessonRow]) -> bool {
    rows.iter().any(|row| row.topic.as_deref() == Some(topic))
}

fn was_told(session: &str, topic: &str) -> bool {
    TOLD.contains(&(session.to_owned(), topic.to_owned()))
}

fn fits_on_a_line(topic: &str) -> bool {
    topic.chars().count() <= NAME_CHARS
        && !topic
            .chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>'))
}

fn names_with_lessons(snapshot: &LessonSnapshot, project: Option<i64>) -> BTreeSet<&str> {
    snapshot
        .for_project(project)
        .iter()
        .filter_map(|lesson| lesson.topic.as_deref())
        .filter(|name| !NOT_RECALLED.iter().any(|start| name.starts_with(start)))
        .filter(|name| fits_on_a_line(name))
        .collect()
}

fn nearest<'a>(asked: &str, names: &BTreeSet<&'a str>) -> Vec<&'a str> {
    let wanted = words(asked);
    let mut scored: Vec<(f64, &str)> = names
        .iter()
        .filter(|name| **name != asked)
        .map(|name| (closeness(&wanted, &words(name)), *name))
        .filter(|(score, _)| *score > 0.0)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    scored
        .into_iter()
        .take(NEAREST)
        .map(|(_, name)| name)
        .collect()
}

pub(super) fn closeness_of(asked: &str, name: &str) -> f64 {
    closeness(&words(asked), &words(name))
}

fn closeness(asked: &BTreeSet<String>, name: &BTreeSet<String>) -> f64 {
    let shared: f64 = asked
        .iter()
        .map(|word| {
            name.iter()
                .map(|other| likeness(word, other))
                .fold(0.0, f64::max)
        })
        .sum();
    if shared == 0.0 {
        return 0.0;
    }
    2.0 * shared / (asked.len() + name.len()) as f64
}

fn likeness(word: &str, other: &str) -> f64 {
    if word == other {
        return 1.0;
    }
    let (short, long) = if word.len() < other.len() {
        (word, other)
    } else {
        (other, word)
    };
    if short.len() >= SHARED_START_CHARS && long.starts_with(short) {
        0.5
    } else {
        0.0
    }
}

fn line(topic: &str, nearest: &[&str]) -> String {
    let nothing = format!("Nothing is stored for the topic \"{topic}\".");
    if nearest.is_empty() {
        return nothing;
    }
    let names: Vec<String> = nearest.iter().map(|name| format!("\"{name}\"")).collect();
    format!(
        "{nothing} The nearest topics that have lessons: {}.",
        names.join(", ")
    )
}

#[cfg(test)]
#[path = "unknown_topic_tests.rs"]
mod tests;
