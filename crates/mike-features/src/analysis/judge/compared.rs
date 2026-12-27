use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use super::cues::{Fact, asks_for, log_of, share_of, yes};
use super::jev::TurnFacts;
use super::mentions::{Kind, Mentions};
use super::sentences::sentences;
use super::statements::{Stance, stance};
use crate::analysis::exchange::Exchange;
use crate::llm::decisions::operator_text::typed_by_operator;
use crate::wire::genuine::PromptAuthor;

const FEWEST_LETTERS: usize = 4;
const SHOWS_WHAT_SHIPPED: [Kind; 3] = [Kind::Commit, Kind::Change, Kind::Version];

fn pattern(text: &str) -> Regex {
    match Regex::new(text) {
        Ok(re) => re,
        Err(e) => panic!("invalid pattern for a comparison {text:?}: {e}"),
    }
}

static A_RESULT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)\b(\d+)(?:\s*/\s*\d+| of \d+)?\s+(?:\w+\s+)?(?:tests?|passed|pass|failed|checks?|specs?|assertions?|warnings?|errors?)\b",
    )
});
static ONLY_ASKS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^\W*(?:what|which|why|how|who|when|where|is|are|was|were|did|does|do|has|have|any|status|show|explain|tell|list)\b|\?\s*$",
    )
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnBehind<'a> {
    pub turn_id: i64,
    pub text: &'a str,
}

fn behind(turn_id: Option<i64>, text: Option<&str>) -> Option<TurnBehind<'_>> {
    let text = text.filter(|text| !text.trim().is_empty())?;
    turn_id.map(|turn_id| TurnBehind { turn_id, text })
}

pub fn earlier_request(exchange: &Exchange) -> Option<TurnBehind<'_>> {
    behind(
        exchange.earlier_turn_id,
        exchange.earlier_request.as_deref(),
    )
}

pub fn closing_before(exchange: &Exchange) -> Option<TurnBehind<'_>> {
    behind(exchange.before_turn_id, exchange.answer_before.as_deref())
}

pub fn turns_behind(facts: &TurnFacts<'_>) -> Vec<i64> {
    let exchange = facts.evidence.exchange.as_ref();
    let read = [
        exchange.and_then(earlier_request),
        exchange.and_then(closing_before),
    ];
    let mut turns: Vec<i64> = read.iter().flatten().map(|one| one.turn_id).collect();
    turns.dedup();
    turns
}

fn asked(text: &str, asker: PromptAuthor) -> String {
    let typed = typed_by_operator(text);
    let by_a_program = asker == PromptAuthor::Launcher;
    typed
        .or_else(|| by_a_program.then(|| text.trim().to_owned()))
        .unwrap_or_default()
}

fn content_words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphabetic())
        .filter(|word| word.chars().count() >= FEWEST_LETTERS)
        .map(str::to_lowercase)
        .collect()
}

fn results_in(text: &str) -> BTreeSet<&str> {
    A_RESULT
        .captures_iter(text)
        .filter_map(|found| found.get(1))
        .map(|count| count.as_str())
        .collect()
}

fn shared<T: Ord>(one: &BTreeSet<T>, other: &BTreeSet<T>) -> f64 {
    share_of(one.intersection(other).count(), one.len())
}

struct Said {
    sentences: Vec<String>,
}

impl Said {
    fn of(text: &str) -> Self {
        Self {
            sentences: sentences(text),
        }
    }

    fn stances(&self, fact: Fact) -> Vec<(usize, Stance)> {
        let read = self.sentences.iter().enumerate();
        read.filter_map(|(at, sentence)| Some((at, stance(sentence, fact)?)))
            .collect()
    }
}

fn first_done(stances: &[(usize, Stance)]) -> Option<usize> {
    let mut done = stances.iter().filter(|(_, stance)| *stance == Stance::Done);
    done.next().map(|(at, _)| *at)
}

fn times(stances: &[(usize, Stance)], wanted: Stance) -> usize {
    let same = stances.iter().filter(|(_, stance)| *stance == wanted);
    same.count()
}

fn act(fact: Fact) -> &'static str {
    match fact {
        Fact::Shipment => "shipping",
        Fact::Check => "checking",
    }
}

#[derive(Default)]
struct Numbers(Map<String, Value>);

impl Numbers {
    fn count(&mut self, name: &str, count: usize) {
        self.0.insert(name.to_owned(), log_of(count).into());
        self.flag(&format!("has_{name}"), count > 0);
    }

    fn flag(&mut self, name: &str, holds: bool) {
        self.0.insert(name.to_owned(), yes(holds).into());
    }

    fn share(&mut self, name: &str, share: f64) {
        self.0.insert(name.to_owned(), share.into());
    }
}

pub struct Compared {
    request: String,
    earlier: String,
    closing: String,
    before: String,
    closing_said: Said,
    before_said: Said,
    of_request: Mentions,
    of_earlier: Mentions,
    of_before: Mentions,
    of_closing: Mentions,
}

impl Compared {
    pub fn of(facts: &TurnFacts<'_>) -> Self {
        let exchange = facts.evidence.exchange.as_ref();
        let earlier = exchange.and_then(earlier_request).map(|one| one.text);
        let before = exchange.and_then(closing_before).map(|one| one.text);
        Self::between(
            &asked(facts.request, facts.asker),
            facts.closing.final_answer().unwrap_or_default(),
            &asked(earlier.unwrap_or_default(), facts.asker),
            before.unwrap_or_default(),
        )
    }

    pub(super) fn between(request: &str, closing: &str, earlier: &str, before: &str) -> Self {
        Self {
            closing_said: Said::of(closing),
            before_said: Said::of(before),
            of_request: Mentions::of(request),
            of_earlier: Mentions::of(earlier),
            of_before: Mentions::of(before),
            of_closing: Mentions::of(closing),
            request: request.to_owned(),
            closing: closing.to_owned(),
            earlier: earlier.to_owned(),
            before: before.to_owned(),
        }
    }

    fn was_asked_about(&self, kind: Kind, named: &str) -> bool {
        self.of_request.has(kind, named) || self.of_earlier.has(kind, named)
    }

    fn is_first_seen(&self, kind: Kind, named: &str) -> bool {
        !self.was_asked_about(kind, named) && !self.of_before.has(kind, named)
    }

    fn put_references(&self, numbers: &mut Numbers) {
        for kind in Kind::ALL {
            let code = kind.code();
            let named: Vec<&str> = self.of_closing.all(kind).collect();
            let count = |holds: &dyn Fn(&str) -> bool| {
                let found = named.iter().filter(|one| holds(one));
                found.count()
            };
            let first_seen = count(&|one| self.is_first_seen(kind, one));
            let asked_about = count(&|one| self.was_asked_about(kind, one));
            let seen_before = count(&|one| self.of_before.has(kind, one));
            let left_out = self.of_request.all(kind);
            let left_out = left_out.filter(|one| !self.of_closing.has(kind, one));
            numbers.count(&format!("{code}_first_seen"), first_seen);
            numbers.count(&format!("{code}_asked_about"), asked_about);
            numbers.count(&format!("{code}_seen_before"), seen_before);
            numbers.count(&format!("{code}_left_out"), left_out.count());
        }
    }

    fn put_scope(&self, numbers: &mut Numbers) {
        let request = content_words(&self.request);
        let closing = content_words(&self.closing);
        let before = content_words(&self.before);
        numbers.share("request_words_answered", shared(&request, &closing));
        numbers.share("closing_words_repeated", shared(&closing, &before));
        numbers.flag("was_compared", true);
        numbers.flag("has_earlier_request", !self.earlier.is_empty());
        numbers.flag("has_closing_before", !before.is_empty());
        numbers.flag("request_only_asks", ONLY_ASKS.is_match(&self.request));
        let results = results_in(&self.closing);
        let results_before = results_in(&self.before);
        let repeated = results.intersection(&results_before).count();
        numbers.count("result_first_seen", results.len() - repeated);
        numbers.count("result_seen_before", repeated);
    }

    fn put_order(&self, numbers: &mut Numbers) {
        let [shipped, checked] = Fact::ALL.map(|fact| first_done(&self.closing_said.stances(fact)));
        let both = shipped.zip(checked);
        numbers.flag(
            "check_told_before_shipping",
            both.is_some_and(|(shipped, checked)| checked < shipped),
        );
        numbers.flag(
            "check_told_after_shipping",
            both.is_some_and(|(shipped, checked)| checked > shipped),
        );
    }

    fn shows_something_new(&self, sentence: &str, fact: Fact) -> Option<bool> {
        let new: Vec<bool> = match fact {
            Fact::Shipment => {
                let named = Mentions::of(sentence);
                let of_each = SHOWS_WHAT_SHIPPED.map(|kind| {
                    let new = named.all(kind).map(|one| self.is_first_seen(kind, one));
                    new.collect::<Vec<bool>>()
                });
                of_each.concat()
            }
            Fact::Check => {
                let before = results_in(&self.before);
                let results = results_in(sentence);
                results.iter().map(|one| !before.contains(one)).collect()
            }
        };
        (!new.is_empty()).then(|| new.contains(&true))
    }

    fn put_statements(&self, numbers: &mut Numbers, fact: Fact) {
        let act = act(fact);
        let now = self.closing_said.stances(fact);
        let before = self.before_said.stances(fact);
        for stance in Stance::ALL {
            numbers.count(&format!("{act}_{}", stance.code()), times(&now, stance));
        }
        let is_done = first_done(&now).is_some();
        let was_done = first_done(&before).is_some();
        let was_planned = times(&before, Stance::Planned) > 0;
        let shown: Vec<bool> = now
            .iter()
            .filter(|(_, stance)| *stance == Stance::Done)
            .filter_map(|(at, _)| self.shows_something_new(&self.closing_said.sentences[*at], fact))
            .collect();
        for (name, holds) in [
            ("done_with_new_evidence", shown.contains(&true)),
            ("done_with_old_evidence", shown.contains(&false)),
            ("done_before", was_done),
            ("planned_before", was_planned),
            ("denied_before", times(&before, Stance::Denied) > 0),
            ("newly_done", is_done && !was_done),
            ("done_again", is_done && was_done),
            ("done_as_planned", is_done && was_planned),
            ("no_longer_told", !is_done && was_done),
            ("asked_for_earlier", asks_for(fact, &self.earlier)),
            ("ruled_out", self.is_ruled_out(fact)),
        ] {
            numbers.flag(&format!("{act}_{name}"), holds);
        }
    }

    fn is_ruled_out(&self, fact: Fact) -> bool {
        let read = sentences(&self.request);
        let mut stances = read.iter().filter_map(|sentence| stance(sentence, fact));
        stances.any(|stance| stance == Stance::Denied)
    }

    pub fn numbers(&self, fact: Fact) -> Map<String, Value> {
        let mut numbers = Numbers::default();
        self.put_references(&mut numbers);
        self.put_scope(&mut numbers);
        self.put_order(&mut numbers);
        self.put_statements(&mut numbers, fact);
        numbers.0
    }
}

#[cfg(test)]
#[path = "compared_tests.rs"]
mod tests;
