use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::purpose::words;
use crate::lesson_evidence::asking::Features;
use crate::store::persistence::lessons::topics::NearTopic;

pub const OFFERED: usize = 12;
pub const OFFERED_WITHOUT_A_VECTOR: usize = 40;
const BY_NAME: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub topic: String,
    pub distance: Option<f64>,
    pub lessons: i64,
    pub example: Option<String>,
    pub named: f64,
}

fn named_in(topic: &str, text_words: &BTreeSet<String>) -> f64 {
    let name = words(topic);
    if name.is_empty() {
        return 0.0;
    }
    name.intersection(text_words).count() as f64 / name.len() as f64
}

fn offer(topic: &str, text_words: &BTreeSet<String>, near: &[&NearTopic]) -> Offer {
    let found = near.iter().find(|n| n.topic == topic);
    Offer {
        topic: topic.to_owned(),
        distance: found.map(|n| n.distance),
        lessons: found.map_or(0, |n| n.lessons),
        example: found.map(|n| n.example.clone()),
        named: named_in(topic, text_words),
    }
}

pub fn offers(existing: &[String], text: &str, near: &[&NearTopic]) -> Vec<Offer> {
    let text_words = words(text);
    let mut by_name: Vec<Offer> = existing
        .iter()
        .map(|topic| offer(topic, &text_words, near))
        .collect();
    by_name.sort_by(|a, b| b.named.total_cmp(&a.named).then(a.topic.cmp(&b.topic)));
    if near.is_empty() {
        by_name.truncate(OFFERED_WITHOUT_A_VECTOR);
        return by_name;
    }
    let mut nearest = by_name.clone();
    nearest.sort_by(|a, b| {
        let distance = |o: &Offer| o.distance.unwrap_or(f64::INFINITY);
        distance(a)
            .total_cmp(&distance(b))
            .then(a.topic.cmp(&b.topic))
    });
    let named: Vec<Offer> = by_name
        .into_iter()
        .filter(|o| o.named > 0.0)
        .take(BY_NAME)
        .collect();
    let mut chosen: Vec<Offer> = nearest
        .iter()
        .filter(|o| !named.contains(o))
        .take(OFFERED - named.len())
        .cloned()
        .collect();
    chosen.extend(named);
    chosen.sort_by(|a, b| {
        let place = |o: &Offer| nearest.iter().position(|n| n == o);
        place(a).cmp(&place(b))
    });
    chosen
}

pub fn features(offers: &[Offer], new_key: &str) -> Features {
    let closest = offers
        .iter()
        .filter_map(|o| o.distance)
        .fold(None, |best: Option<f64>, d| {
            Some(best.map_or(d, |b| b.min(d)))
        });
    let near = |distance: Option<f64>| distance.map_or(0.0, |d| 1.0 - d);
    let mut found = Features::new();
    let mut put = |option: &str, name: &str, value: f64| {
        found.insert(format!("opt/{option}/{name}"), json!(value));
    };
    for offer in offers.iter().filter(|o| !o.topic.contains('/')) {
        put(&offer.topic, "closeness", near(offer.distance));
        put(
            &offer.topic,
            "behind_the_closest",
            closest
                .zip(offer.distance)
                .map_or(0.0, |(best, own)| own - best),
        );
        put(&offer.topic, "named_in_text", offer.named);
        put(
            &offer.topic,
            "lessons",
            (1.0 + offer.lessons.max(0) as f64).ln(),
        );
        put(&offer.topic, "is_new", 0.0);
    }
    put(new_key, "is_new", 1.0);
    put(new_key, "closest_topic", near(closest));
    found
}

pub fn criterion(offer: &Offer) -> String {
    match &offer.example {
        Some(example) => format!("lessons about {}, such as: {example}", offer.topic),
        None => format!("lessons about {}", offer.topic),
    }
}

pub fn names<'a>(offered: impl IntoIterator<Item = &'a Vec<Offer>>) -> Value {
    let all: BTreeSet<&str> = offered
        .into_iter()
        .flatten()
        .map(|o| o.topic.as_str())
        .collect();
    json!(all)
}

#[cfg(test)]
#[path = "topic_offer_tests.rs"]
mod tests;
