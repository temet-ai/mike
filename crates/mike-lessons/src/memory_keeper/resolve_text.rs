use std::collections::BTreeSet;

const MIN_WORD_CHARS: usize = 3;
const MIN_TICKET_PREFIX_CHARS: usize = 2;
const MIN_TICKET_DIGITS: usize = 2;

const DEICTIC_PHRASES: &[&str] = &[
    "continue",
    "continuing",
    "carry on",
    "carrying on",
    "where are we",
    "where were we",
    "where we are",
    "where we left",
    "left off",
    "what's the status",
    "whats the status",
    "what is the status",
    "status",
    "pick up",
    "pick this up",
    "pick it up",
    "picking up",
    "resume",
    "resuming",
    "the open epic",
    "the open thread",
    "the open work",
    "the open task",
    "the open item",
    "that epic",
    "that thread",
    "that decision",
    "the last decision",
];

const STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "have", "has", "are", "was", "were",
    "can", "you", "our", "your", "what", "where", "how", "why", "when", "will", "would", "should",
    "could", "let", "lets", "please", "about", "into", "its", "not", "but", "all", "any", "now",
    "then", "there", "here", "who", "which", "just", "also", "get", "got", "new", "one", "two",
    "out", "too", "their", "them", "they", "been", "did", "does", "doing", "done", "want", "need",
    "continue", "resume", "open", "work", "thread", "epic", "status", "carry", "pick", "back",
    "last", "thing", "still", "left", "off", "decision",
];

pub struct Text {
    lower: String,
    tickets: Vec<String>,
}

impl Text {
    pub fn new(raw: &str) -> Self {
        Self {
            lower: raw.to_lowercase(),
            tickets: tickets(raw),
        }
    }

    pub fn mentions(&self, slug: &str, haystack: &str) -> bool {
        names(&self.lower, slug)
            || self
                .tickets
                .iter()
                .any(|ticket| contains_bounded(haystack, ticket))
    }
}

impl Text {
    pub fn mentions_phrase(&self, phrase: &str) -> bool {
        contains_bounded(&self.lower, phrase)
    }
}

const HARNESS_TAGS: &[&str] = &[crate::wire::system_reminder::TAG, "task-notification"];

pub fn operator_text(prompt: &str) -> Option<String> {
    let mut text = prompt.to_owned();
    for tag in HARNESS_TAGS {
        text = without_tag(&text, tag);
    }
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

const MACHINE_LEADS: &[&str] = &[
    "Mail from ",
    "[mike-mail:",
    "<channel source=",
    "[mike work registry]",
    "The main thread has been idle since ",
    "The user stepped away and is coming back. Recap in under 40 words",
    "The tether plugin sent a message:",
    "Another Claude session sent a message:",
];

pub fn typed_words(text: &str) -> String {
    let Some(clean) = operator_text(text) else {
        return String::new();
    };
    let kept: Vec<&str> = clean
        .split("\n\n")
        .filter(|paragraph| {
            let lead = paragraph.trim_start();
            !MACHINE_LEADS
                .iter()
                .any(|machine| lead.starts_with(machine))
        })
        .collect();
    kept.join("\n\n").trim().to_owned()
}

pub fn typed_text(prompt: &str) -> Option<String> {
    let words = typed_words(prompt);
    (!words.is_empty()).then_some(words)
}

fn without_tag(text: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(&open) {
        out.push_str(&rest[..start]);
        rest = match rest[start..].find(&close) {
            Some(end) => &rest[start + end + close.len()..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

pub fn is_deictic(prompt: &str) -> bool {
    let normalised = prompt.to_lowercase().replace('\u{2019}', "'");
    DEICTIC_PHRASES
        .iter()
        .any(|phrase| contains_bounded(&normalised, phrase))
}

pub fn tokenize(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| {
            word.chars().count() >= MIN_WORD_CHARS && !STOPWORDS.contains(&word.as_str())
        })
        .collect()
}

pub fn tickets(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|token| is_ticket(token))
        .map(str::to_lowercase)
        .collect()
}

fn is_ticket(token: &str) -> bool {
    let Some((prefix, number)) = token.rsplit_once('-') else {
        return false;
    };
    prefix.len() >= MIN_TICKET_PREFIX_CHARS
        && prefix.chars().all(|c| c.is_ascii_uppercase())
        && number.len() >= MIN_TICKET_DIGITS
        && number.chars().all(|c| c.is_ascii_digit())
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

pub fn contains_bounded(haystack: &str, needle: &str) -> bool {
    bounded(haystack, needle).next().is_some()
}

fn bounded<'a>(haystack: &'a str, needle: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    haystack
        .match_indices(needle)
        .filter(|(_, matched)| !matched.is_empty())
        .map(|(start, matched)| (&haystack[..start], &haystack[start + matched.len()..]))
        .filter(|(before, after)| {
            !before.ends_with(is_word_char) && !after.starts_with(is_word_char)
        })
}

const BRANCH_KINDS: &[&str] = &[
    "feat/",
    "feature/",
    "fix/",
    "chore/",
    "refactor/",
    "perf/",
    "docs/",
    "test/",
];
const REMOTE: &str = "origin/";
const THREADS_FOLDER: &str = "threads/";

fn splits_words(c: char) -> bool {
    c.is_whitespace() || "`\"'()[]<>{},;|=?&#".contains(c)
}

fn is_in_the_threads_folder(before: &str) -> bool {
    let path = before.rsplit(splits_words).next().unwrap_or_default();
    path.strip_suffix(THREADS_FOLDER)
        .is_some_and(|folder| folder.is_empty() || folder.ends_with('/'))
}

fn is_a_file_or_folder(before: &str, after: &str) -> bool {
    let path = before.rsplit(splits_words).next().unwrap_or_default();
    let has_an_extension = after
        .strip_prefix('.')
        .is_some_and(|rest| rest.starts_with(char::is_alphanumeric));
    has_an_extension
        || after.starts_with('/')
        || path.contains('/') && !BRANCH_KINDS.contains(&path.strip_prefix(REMOTE).unwrap_or(path))
}

pub fn names_by_folder(text: &str, slug: &str) -> bool {
    bounded(text, slug).any(|(before, _)| is_in_the_threads_folder(before))
}

pub fn names(text: &str, slug: &str) -> bool {
    bounded(text, slug).any(|(before, after)| {
        is_in_the_threads_folder(before) || !is_a_file_or_folder(before, after)
    })
}

#[cfg(test)]
#[path = "resolve_text_tests.rs"]
mod tests;
