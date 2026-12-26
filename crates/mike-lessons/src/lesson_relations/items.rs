use serde_json::json;

use super::decide::{CITES_KEY, Cite, PairDecision, RELATION_KEY, UNRELATED, newer_first};
use crate::lesson_evidence::asking::{Features, Item, NOTHING_DONE, about, lesson_source};
use crate::lesson_evidence::keys;
use crate::lesson_evidence::pair::{PairText, features as pair_features};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::ItemEffect;
use crate::store::persistence::lesson_relations::CandidateLessonPair;

const CONSUMER: &str = "lesson_relations";

pub fn features(pair: &CandidateLessonPair, cite: Option<&Cite>) -> Features {
    let (newer, _) = newer_first(pair);
    let a_is_newer = newer == pair.lesson_a_id;
    let (newer, older) = if a_is_newer {
        (&pair.lesson_a_text, &pair.lesson_b_text)
    } else {
        (&pair.lesson_b_text, &pair.lesson_a_text)
    };
    let mut found = pair_features(&PairText { newer, older });
    let days = (pair.lesson_a_created_at - pair.lesson_b_created_at)
        .num_days()
        .abs();
    found.insert("closeness".to_owned(), json!(1.0 - pair.distance));
    found.insert("days_apart".to_owned(), json!((1.0 + days as f64).ln()));
    let yes = |holds: bool| json!(f64::from(u8::from(holds)));
    found.insert("one_names_the_other".to_owned(), yes(cite.is_some()));
    found
}

pub fn items(pair: &CandidateLessonPair, cite: Option<&Cite>) -> Vec<Item> {
    let (newer, older) = newer_first(pair);
    let item = |key: &str| {
        Item::new(key, keys::pair(newer, older))
            .group(keys::family(older))
            .features(features(pair, cite))
    };
    let mut items = vec![item(RELATION_KEY)];
    if cite.is_some_and(|c| !c.certain) {
        items.push(item(CITES_KEY));
    }
    items
}

pub fn asked_about(pair: &CandidateLessonPair, items: &[Item]) -> DecisionSubject {
    let (newer, older) = newer_first(pair);
    let sources = vec![lesson_source(newer, None), lesson_source(older, None)];
    let key = Some(keys::pair(newer, older));
    about(DecisionSubject::default(), key, items, sources)
}

pub fn effects(
    decision: Option<&PairDecision>,
    pair: &CandidateLessonPair,
    items: &[Item],
    in_force: bool,
) -> Vec<ItemEffect> {
    let Some(decision) = decision else {
        return Vec::new();
    };
    let (kind, cites) = match decision {
        PairDecision::Cites { kind, .. } => (*kind, true),
        PairDecision::Relation { kind, .. } => (*kind, false),
        PairDecision::Unrelated(_) => (UNRELATED, false),
    };
    let (newer, older) = newer_first(pair);
    items
        .iter()
        .map(|item| {
            let about_the_number = item.question_key == CITES_KEY;
            let linked = if about_the_number {
                cites
            } else {
                kind != UNRELATED
            };
            let action = if in_force && linked {
                kind
            } else {
                NOTHING_DONE
            };
            let mut effect = ItemEffect::new(item.question_key.clone(), CONSUMER, action);
            effect.effective = in_force.then(|| {
                if about_the_number {
                    json!(cites)
                } else {
                    json!(kind)
                }
            });
            effect.destination = Some(keys::pair(newer, older));
            effect
        })
        .collect()
}

#[cfg(test)]
#[path = "items_tests.rs"]
mod tests;
