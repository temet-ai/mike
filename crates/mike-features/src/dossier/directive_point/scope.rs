use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use crate::point_evidence::place::Place;
use crate::point_evidence::wording;

static OTHER_MEANING: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\bpush(es|ed|ing)? (back|for|through|the (button|limits?))\b|\bcommit(s|ted|ting)? to\b",
    )
    .ok()
});
static FROM_NOW_ON: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(always|never|from now on|every time|whenever|going forward|in future|by default)\b",
    )
    .ok()
});
static THIS_ONCE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(this time|for now|just this|only this|today|yet|once more)\b").ok()
});

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Lasts {
    Standing,
    ThisTime,
    #[default]
    NotSaid,
}

impl Lasts {
    pub fn code(self) -> &'static str {
        match self {
            Self::Standing => "standing",
            Self::ThisTime => "this_time",
            Self::NotSaid => "not_said",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scope {
    pub place: Place,
    pub condition: Option<String>,
    pub lasts: Lasts,
    pub negated: bool,
    pub question: bool,
    pub about_somebody_else: bool,
    pub past: bool,
    pub other_meaning: bool,
}

fn found(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_some_and(|re| re.is_match(text))
}

impl Scope {
    pub fn read(sentence: &str, matched: &str, place: Place) -> Self {
        let around = sentence.replacen(matched, " ", 1);
        let before = sentence.find(matched).map_or("", |at| &sentence[..at]);
        Self {
            place,
            condition: wording::condition_in(sentence),
            lasts: if found(&FROM_NOW_ON, sentence) {
                Lasts::Standing
            } else if found(&THIS_ONCE, sentence) {
                Lasts::ThisTime
            } else {
                Lasts::NotSaid
            },
            negated: wording::is_negated(&around),
            question: wording::is_question(sentence),
            about_somebody_else: wording::is_about_somebody_else(sentence),
            past: wording::is_past(before),
            other_meaning: found(&OTHER_MEANING, sentence),
        }
    }

    pub fn beside_other_prohibitions(mut self, sentence: &str, matched: &[&str]) -> Self {
        let around = matched.iter().fold(sentence.to_owned(), |left, text| {
            left.replacen(text, " ", 1)
        });
        self.negated = wording::is_negated(&around);
        self
    }

    pub fn may_grant(&self) -> bool {
        self.place.is_the_authors_own_words()
    }

    pub fn grants_by_itself(&self) -> bool {
        self.may_grant()
            && !(self.negated
                || self.question
                || self.about_somebody_else
                || self.past
                || self.other_meaning)
    }
}

pub fn matched_text<'a>(prompt: &'a str, span: &Range<usize>) -> &'a str {
    prompt.get(span.clone()).unwrap_or_default()
}
