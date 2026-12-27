use std::sync::LazyLock;

use regex::Regex;

use crate::store::persistence::reply_links::{EARLIER, LATER};
use crate::turn_examples::claims::is_the_same_id;

const SHORTEST_QUOTE: usize = 40;

fn pattern(text: &str) -> Regex {
    match Regex::new(text) {
        Ok(re) => re,
        Err(e) => panic!("invalid pattern for what a message names {text:?}: {e}"),
    }
}

static A_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(\[(?:Image|Pasted text) )?(?:#|/pull/|/issues/|/merge_requests/)(\d{2,})\b")
});
static AN_ID: LazyLock<Regex> = LazyLock::new(|| pattern(r"\b[0-9a-f]{7,40}\b"));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Quote,
    Name,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pointer {
    pub at: &'static str,
    pub by: By,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Shown<'a> {
    pub request: &'a str,
    pub answer: &'a str,
}

#[derive(Debug, Default)]
struct Names<'a> {
    numbers: Vec<&'a str>,
    ids: Vec<&'a str>,
}

impl<'a> Names<'a> {
    fn of(text: &'a str) -> Self {
        let numbers = A_NUMBER
            .captures_iter(text)
            .filter(|found| found.get(1).is_none())
            .filter_map(|found| found.get(2));
        let is_an_id = |id: &&str| {
            id.contains(|c: char| c.is_ascii_digit())
                && id.contains(|c: char| c.is_ascii_lowercase())
        };
        Self {
            numbers: numbers.map(|number| number.as_str()).collect(),
            ids: AN_ID
                .find_iter(text)
                .map(|id| id.as_str())
                .filter(is_an_id)
                .collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.numbers.is_empty() && self.ids.is_empty()
    }

    fn found_in(&self, shown: Shown<'_>) -> Found {
        let (request, answer) = (Names::of(shown.request), Names::of(shown.answer));
        let has_number =
            |number: &&str| request.numbers.contains(number) || answer.numbers.contains(number);
        let has_id = |id: &&str| {
            let mut there = request.ids.iter().chain(&answer.ids);
            there.any(|other| is_the_same_id(id, other))
        };
        let there = self
            .numbers
            .iter()
            .filter(|number| has_number(number))
            .count()
            + self.ids.iter().filter(|id| has_id(id)).count();
        match there {
            0 => Found::Nothing,
            all if all == self.numbers.len() + self.ids.len() => Found::All,
            _ => Found::Some,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    All,
    Some,
    Nothing,
}

fn lines(message: &str) -> impl Iterator<Item = &str> {
    message
        .lines()
        .map(|line| line.trim_matches([' ', '\t', '\r', '>', '*', '-']))
        .filter(|line| !line.is_empty())
}

fn is_a_quote(line: &str, answer: &str) -> bool {
    line.chars().count() >= SHORTEST_QUOTE && answer.contains(line)
}

fn quotes(message: &str, answer: &str) -> bool {
    lines(message).any(|line| is_a_quote(line, answer))
}

fn comments_on(message: &str, answer: &str) -> bool {
    lines(message).any(|line| !is_a_quote(line, answer))
}

pub fn points_at(message: &str, later: Shown<'_>, earlier: Shown<'_>) -> Option<Pointer> {
    let quoted = [(LATER, later.answer), (EARLIER, earlier.answer)];
    let mut quoted = quoted
        .into_iter()
        .filter(|(_, answer)| quotes(message, answer));
    if let Some((at, answer)) = quoted.next() {
        let is_the_only_one = quoted.next().is_none();
        return (is_the_only_one && comments_on(message, answer))
            .then_some(Pointer { at, by: By::Quote });
    }
    let names = Names::of(message);
    if names.is_empty() {
        return None;
    }
    let at = match (names.found_in(later), names.found_in(earlier)) {
        (Found::All, Found::Nothing) => LATER,
        (Found::Nothing, Found::All) => EARLIER,
        _ => return None,
    };
    Some(Pointer { at, by: By::Name })
}

#[cfg(test)]
#[path = "pointer_tests.rs"]
mod tests;
