use std::collections::BTreeMap;

use serde_json::Value;

use super::pick::NONE_KEY;
use super::resolve::{Pick, Signal};
use super::resolve_text::is_deictic;
use crate::llm::decisions::likeness::{Numbers, Rarity, Words, flag, highest, leads};

const SHORT_MESSAGE_WORDS: usize = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tie {
    pub linked: bool,
    pub latest: bool,
}

pub type Ties = BTreeMap<String, Tie>;

pub fn ties(candidates: &[Pick]) -> Ties {
    candidates
        .iter()
        .map(|pick| {
            let tie = Tie {
                linked: pick.signals.contains(&Signal::LinkedSession),
                latest: pick.signals.contains(&Signal::OwnLatest),
            };
            (pick.slug.clone(), tie)
        })
        .collect()
}

struct Card<'a> {
    slug: &'a str,
    name: Words,
    all: Words,
    days: Option<f64>,
    tie: Tie,
}

struct Reading<'a> {
    cards: Vec<Card<'a>>,
    said: Vec<f64>,
    earlier: Vec<f64>,
    message: Words,
    points_back: bool,
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn cards<'a>(state: &'a Value, ties: &Ties) -> Vec<Card<'a>> {
    let listed = state["candidate_threads"].as_array();
    listed
        .into_iter()
        .flatten()
        .filter_map(|card| {
            let slug = card["slug"].as_str()?;
            Some(Card {
                slug,
                name: Words::of(slug),
                all: Words::of(&format!(
                    "{slug} {} {}",
                    text(card, "title"),
                    text(card, "goal")
                )),
                days: card["days_since_checkpoint"].as_f64(),
                tie: ties.get(slug).copied().unwrap_or_default(),
            })
        })
        .collect()
}

fn read<'a>(state: &'a Value, ties: &Ties) -> Reading<'a> {
    let cards = cards(state, ties);
    let turns: Vec<&str> = state["recent_turns_newest_first"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let said = text(state, "operator_message");
    let (message, turns) = (Words::of(said), Words::of(&turns.join(" ")));
    let rarity = Rarity::among(cards.iter().map(|card| &card.all));
    let share = |asked: &Words| -> Vec<f64> {
        cards
            .iter()
            .map(|card| rarity.share(asked, &card.all))
            .collect()
    };
    Reading {
        said: share(&message),
        earlier: share(&turns),
        points_back: is_deictic(said),
        message,
        cards,
    }
}

fn is_short(message: &Words) -> bool {
    message.len() <= SHORT_MESSAGE_WORDS
}

pub fn of_the_choice(state: &Value, ties: &Ties) -> Value {
    let reading = read(state, ties);
    let (said_leads, earlier_leads) = (leads(&reading.said), leads(&reading.earlier));
    let mut numbers = Numbers::default();
    for (at, card) in reading.cards.iter().enumerate() {
        for (name, value) in [
            ("said", reading.said[at]),
            ("said_lead", said_leads[at]),
            ("name", card.name.share_in(&reading.message)),
            ("earlier", reading.earlier[at]),
            ("earlier_lead", earlier_leads[at]),
            ("place", 1.0 / (1.0 + at as f64)),
            ("age", card.days.unwrap_or(0.0).max(0.0).ln_1p()),
            ("linked", flag(card.tie.linked)),
            ("latest", flag(card.tie.latest)),
            (
                "latest_and_points_back",
                flag(card.tie.latest && reading.points_back),
            ),
        ] {
            numbers.of_option(card.slug, name, value);
        }
    }
    for (name, value) in of_all(&reading) {
        numbers.of_option(NONE_KEY, &format!("none_{name}"), value);
    }
    numbers.of_option(NONE_KEY, "none", 1.0);
    numbers.into_value()
}

fn of_all(reading: &Reading<'_>) -> [(&'static str, f64); 8] {
    let any = |wanted: fn(&Tie) -> bool| flag(reading.cards.iter().any(|card| wanted(&card.tie)));
    let newest = reading
        .cards
        .iter()
        .filter_map(|card| card.days)
        .fold(f64::INFINITY, f64::min);
    [
        ("said", highest(&reading.said)),
        ("earlier", highest(&reading.earlier)),
        ("linked", any(|tie| tie.linked)),
        ("latest", any(|tie| tie.latest)),
        ("points_back", flag(reading.points_back)),
        ("short", flag(is_short(&reading.message))),
        ("offered", (reading.cards.len() as f64).ln_1p()),
        (
            "age",
            if newest.is_finite() {
                newest.max(0.0).ln_1p()
            } else {
                0.0
            },
        ),
    ]
}

pub fn of_any(state: &Value, ties: &Ties) -> Value {
    let mut numbers = Numbers::default();
    for (name, value) in of_all(&read(state, ties)) {
        numbers.set(name, value);
    }
    numbers.into_value()
}

#[cfg(test)]
#[path = "pick_numbers_tests.rs"]
mod tests;
