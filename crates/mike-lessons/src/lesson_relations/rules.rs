use crate::store::persistence::lesson_relations::CandidateLessonPair;

use super::evidence;

const OTHER_NUMBERED_THINGS: [&str; 15] = [
    "issue",
    "issues",
    "pr",
    "prs",
    "request",
    "requests",
    "mr",
    "ticket",
    "bug",
    "milestone",
    "step",
    "item",
    "run",
    "turn",
    "commit",
];
const REPLACING_WORDS: [&str; 5] = [
    "replaces",
    "supersedes",
    "overrides",
    "corrects",
    "instead of",
];
const WORDING_CHARS: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Names {
    TheLesson,
    SomethingElse,
    Unclear,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub quote: String,
    pub char_start: usize,
    pub char_end: usize,
    pub names: Names,
    pub says_it_replaces: bool,
}

fn what_it_names(quote: &str, before: &str) -> Names {
    if !quote.starts_with('#') {
        return Names::TheLesson;
    }
    if before.ends_with(|c: char| c.is_alphanumeric()) {
        return Names::SomethingElse;
    }
    let last_word = before
        .split(|c: char| !c.is_alphanumeric())
        .rfind(|word| !word.is_empty())
        .unwrap_or_default()
        .to_lowercase();
    if OTHER_NUMBERED_THINGS.contains(&last_word.as_str()) {
        Names::SomethingElse
    } else {
        Names::Unclear
    }
}

fn says_it_replaces(before: &str) -> bool {
    let from = before
        .char_indices()
        .rev()
        .nth(WORDING_CHARS - 1)
        .map_or(0, |(at, _)| at);
    let near = before[from..].to_lowercase();
    REPLACING_WORDS.iter().any(|word| near.contains(word))
}

pub fn find_artifact_reference(citing_text: &str, cited_lesson_id: i64) -> Option<Reference> {
    let pattern = format!(r"(?i)\blessons?\s*[:#]?\s*{cited_lesson_id}\b|#{cited_lesson_id}\b");
    let re = regex::Regex::new(&pattern).ok()?;
    re.find_iter(citing_text)
        .map(|m| {
            let before = &citing_text[..m.start()];
            Reference {
                quote: m.as_str().to_owned(),
                char_start: before.chars().count(),
                char_end: citing_text[..m.end()].chars().count(),
                names: what_it_names(m.as_str(), before),
                says_it_replaces: says_it_replaces(before),
            }
        })
        .filter(|found| found.names != Names::SomethingElse)
        .min_by_key(|found| (found.names != Names::TheLesson, !found.says_it_replaces))
}

pub fn shared_subject_tokens(text_a: &str, text_b: &str) -> Vec<String> {
    let tokens = |t: &str| -> std::collections::BTreeSet<String> {
        t.split(|c: char| !c.is_ascii_alphabetic())
            .filter(|w| w.len() >= 4)
            .map(str::to_ascii_lowercase)
            .collect()
    };
    tokens(text_a)
        .intersection(&tokens(text_b))
        .cloned()
        .collect()
}

const MIN_SHARED_SUBJECT_TOKENS: usize = 8;

pub fn find_resolution_supersession(pair: &CandidateLessonPair) -> Option<(i64, i64)> {
    let a_spans = evidence::extract_polarity_spans(&pair.lesson_a_text);
    let b_spans = evidence::extract_polarity_spans(&pair.lesson_b_text);

    let (marked_id, marked_created_at, unmarked_id, unmarked_created_at) =
        match (a_spans.is_empty(), b_spans.is_empty()) {
            (false, true) => (
                pair.lesson_a_id,
                pair.lesson_a_created_at,
                pair.lesson_b_id,
                pair.lesson_b_created_at,
            ),
            (true, false) => (
                pair.lesson_b_id,
                pair.lesson_b_created_at,
                pair.lesson_a_id,
                pair.lesson_a_created_at,
            ),
            _ => return None,
        };

    if marked_created_at <= unmarked_created_at {
        return None;
    }
    if shared_subject_tokens(&pair.lesson_a_text, &pair.lesson_b_text).len()
        < MIN_SHARED_SUBJECT_TOKENS
    {
        return None;
    }

    Some((marked_id, unmarked_id))
}
