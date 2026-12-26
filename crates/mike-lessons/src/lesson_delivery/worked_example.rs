use std::collections::{BTreeSet, HashSet};

use super::said::{is_denial, plain_words, sentences, words};
use crate::lesson_proposer::purpose::stem;

pub const TOPIC: &str = "technique:";

const OPENING: &str = "Previously, when ";
const PROOF: &str = " Verified by ";
const LIMITS: &str = " Limits: ";
const FEWEST_CUES: usize = 2;
const FEWEST_STEPS: usize = 2;
const CONNECTIVES: [&str; 9] = [
    "because", "when", "while", "if", "from", "into", "after", "before", "but",
];
const DENYING: [&str; 13] = [
    "no", "not", "never", "without", "none", "dont", "doesnt", "didnt", "isnt", "arent", "wasnt",
    "havent", "hasnt",
];
const SETTLED: [&str; 14] = [
    "fixed",
    "resolved",
    "solved",
    "gone",
    "pass",
    "passes",
    "passed",
    "passing",
    "green",
    "works",
    "worked",
    "succeeds",
    "succeeded",
    "healthy",
];
static PLATFORMS: [(&str, &str); 13] = [
    ("macos", "macos"),
    ("mac", "macos"),
    ("macs", "macos"),
    ("osx", "macos"),
    ("darwin", "macos"),
    ("linux", "linux"),
    ("ubuntu", "linux"),
    ("debian", "linux"),
    ("windows", "windows"),
    ("wsl", "windows"),
    ("freebsd", "freebsd"),
    ("android", "android"),
    ("ios", "ios"),
];

pub fn is_worked_example(topic: Option<&str>) -> bool {
    topic.is_some_and(|topic| topic.starts_with(TOPIC))
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Now<'a> {
    pub prompt: &'a str,
    pub earlier: &'a str,
    pub last_reply: &'a str,
    pub done: &'a str,
}

impl Now<'_> {
    pub(super) fn situation(&self) -> Situation {
        Situation::of(&[self.prompt, self.last_reply])
    }

    pub(super) fn all_words(&self) -> HashSet<String> {
        words_in(&[self.prompt, self.earlier, self.last_reply, self.done])
    }
}

fn words_in(texts: &[&str]) -> HashSet<String> {
    texts
        .iter()
        .flat_map(|text| words(text))
        .filter(|word| !is_denial(word))
        .collect()
}

fn denies(text: &str) -> bool {
    plain_words(text)
        .iter()
        .any(|word| DENYING.contains(&word.as_str()))
}

fn settled(text: &str) -> HashSet<String> {
    plain_words(text)
        .into_iter()
        .filter(|word| SETTLED.contains(&word.as_str()))
        .collect()
}

fn platforms(text: &str) -> BTreeSet<&'static str> {
    plain_words(text)
        .iter()
        .filter_map(|word| PLATFORMS.iter().find(|(name, _)| *name == word.as_str()))
        .map(|(_, platform)| *platform)
        .collect()
}

fn is_cue(word: &str) -> bool {
    !CONNECTIVES.contains(&word) && !PLATFORMS.iter().any(|(name, _)| stem(name) == word)
}

fn exact_names(text: &str) -> HashSet<String> {
    text.split_whitespace()
        .filter(|token| platforms(token).is_empty() && is_a_name(token))
        .flat_map(words)
        .filter(|word| !is_denial(word))
        .collect()
}

fn is_a_name(token: &str) -> bool {
    let inner = token.trim_matches(|c: char| !c.is_alphanumeric());
    token.starts_with('`')
        || inner.contains(['_', '/', '.', ':'])
        || inner.chars().any(|c| c.is_ascii_digit())
        || inner.chars().filter(|c| c.is_uppercase()).count() > 1
}

pub(super) struct Situation {
    plain: HashSet<String>,
    denied: HashSet<String>,
    settled: HashSet<String>,
    platforms: BTreeSet<&'static str>,
}

impl Situation {
    fn of(texts: &[&str]) -> Self {
        let (denied, plain): (Vec<&str>, Vec<&str>) = texts
            .iter()
            .flat_map(|text| sentences(text))
            .partition(|sentence| denies(sentence));
        Self {
            plain: words_in(&plain),
            denied: words_in(&denied),
            settled: texts.iter().flat_map(|text| settled(text)).collect(),
            platforms: texts.iter().flat_map(|text| platforms(text)).collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Known {
    Mentioned,
    Stated,
}

impl Known {
    fn one_in(self) -> usize {
        match self {
            Self::Mentioned => 4,
            Self::Stated => 2,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct WorkedExample {
    cue: HashSet<String>,
    names: HashSet<String>,
    platforms: BTreeSet<&'static str>,
    denies: bool,
    settled: HashSet<String>,
    method: HashSet<String>,
}

impl WorkedExample {
    pub fn read(text: &str) -> Option<Self> {
        let (trigger, rest) = text.trim().strip_prefix(OPENING)?.split_once(", ")?;
        let (method, rest) = rest.split_once(PROOF)?;
        let (proof, limits) = rest.split_once(LIMITS)?;
        let says_something = |part: &str| part.chars().any(char::is_alphanumeric);
        if !says_something(proof) || !says_something(limits) {
            return None;
        }
        let about = words_in(&[trigger]);
        let method: HashSet<String> = words_in(&[method]).difference(&about).cloned().collect();
        let cue: HashSet<String> = about.into_iter().filter(|word| is_cue(word)).collect();
        if cue.len() < FEWEST_CUES || method.is_empty() {
            return None;
        }
        Some(Self {
            cue,
            method,
            names: exact_names(trigger),
            platforms: platforms_of(trigger, limits)?,
            denies: denies(trigger),
            settled: settled(trigger),
        })
    }

    pub(super) fn cue_met(&self, now: &Situation) -> Option<f32> {
        let in_scope = if self.platforms.is_empty() {
            true
        } else {
            !now.platforms.is_empty() && now.platforms.is_subset(&self.platforms)
        };
        let still_open = now.settled.is_subset(&self.settled);
        let denied_alike = !self.denies || !now.denied.is_empty();
        if !(in_scope && still_open && denied_alike) {
            return None;
        }
        let said =
            |word: &String| now.plain.contains(word) || (self.denies && now.denied.contains(word));
        let met = self.cue.iter().filter(|word| said(word)).count();
        let enough = met >= FEWEST_CUES && met * 3 >= self.cue.len() * 2;
        (enough && self.names.iter().all(said)).then(|| met as f32 / self.cue.len() as f32)
    }

    pub(super) fn method_is(&self, known: Known, said: &HashSet<String>) -> bool {
        let given = self.method.intersection(said).count();
        given >= FEWEST_STEPS.min(self.method.len()) && given * known.one_in() >= self.method.len()
    }

    pub(super) fn method_is_stated_in(&self, text: &str) -> bool {
        self.method_is(Known::Stated, &words_in(&[text]))
    }
}

fn platforms_of(trigger: &str, limits: &str) -> Option<BTreeSet<&'static str>> {
    let named = platforms(trigger);
    if !named.is_empty() {
        return Some(named);
    }
    let limited = platforms(limits);
    (limited.is_empty() || (limited.len() == 1 && !denies(limits))).then_some(limited)
}

#[cfg(test)]
#[path = "worked_example_tests.rs"]
mod tests;
