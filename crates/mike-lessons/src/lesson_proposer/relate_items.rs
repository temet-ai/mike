use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::placement::{Home, Placement};
use super::placement_pick::{COVERED_KEY, HOME_KEY, NO_DOCUMENT, PERSONA_KEY, documents};
use super::relate::{
    CandidateDecision, RelateAnswer, Relation, WOULD_LOSE, WriteAction, WriteTimeVerdict,
};
use super::relate_pick::relation_key;
use crate::lesson_evidence::asking::{Features, Item, NOTHING_DONE, lesson_source};
use crate::lesson_evidence::pair::{PairText, features as pair_features};
use crate::lesson_evidence::text::{Details, content_words, details_missing_from, share};
use crate::lesson_evidence::{keys, wording};
use crate::llm::decisions::likeness::{flag, highest, leads, mentions};
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::trace::{ItemEffect, SourceRef};
use crate::store::persistence::lessons::write_time::NeighbourLesson;
use crate::store::persistence::project_knowledge::GuidanceRow;

const STORED_AS: &str = "lesson_write";
const PLACED_AS: &str = "lesson_placement";
const LINKED_ONLY: &str = "linked_only";
const NOT_SAFE: &str = "would_lose_guidance_or_not_sure";
const NO_REPLACEMENT: &str = "no_usable_replacement";
const SKIPPED_FOR_ANOTHER: &str = "skipped_for_another_lesson";
const NOT_PLACED_THERE: &str = "not_placed_there";

fn neighbour_features(rule: &str, neighbour: &NeighbourLesson) -> Features {
    let mut found = pair_features(&PairText {
        newer: rule,
        older: &neighbour.text,
    });
    found.insert(
        "closeness".to_owned(),
        json!(1.0 - f64::from(neighbour.distance)),
    );
    let by_person = matches!(neighbour.source.as_str(), "operator" | "directive");
    found.insert(
        "stored_by_a_person".to_owned(),
        json!(f64::from(u8::from(by_person))),
    );
    found
}

fn part_of(words: &BTreeSet<String>, text: &str) -> f64 {
    let shared = words.intersection(&content_words(text)).count();
    share(shared, words.len())
}

fn document_features(text: &str, shown: &[GuidanceRow]) -> Features {
    let docs = documents(shown);
    if docs.iter().any(|d| d.relative_path.is_empty()) {
        return Features::new();
    }
    let words = content_words(text);
    let details = Details::of(text).len();
    let close: Vec<f64> = docs
        .iter()
        .map(|d| d.similarity.filter(|s| s.is_finite()).unwrap_or(0.0))
        .collect();
    let said: Vec<f64> = docs.iter().map(|d| part_of(&words, &d.body)).collect();
    let held: Vec<f64> = docs
        .iter()
        .map(|d| {
            let missing = details_missing_from(text, &d.body).len();
            share(details.saturating_sub(missing), details)
        })
        .collect();
    let (close_lead, said_lead) = (leads(&close), leads(&said));
    let mut found = Features::new();
    let mut put = |option: &str, name: &str, value: f64| {
        found.insert(format!("opt/{option}/{name}"), json!(value));
    };
    for (at, doc) in docs.iter().enumerate() {
        let path = doc.relative_path.as_str();
        let is_named = mentions(text, path) || mentions(text, &doc.display_name());
        put(path, "closeness", close[at]);
        put(path, "closeness_lead", close_lead[at]);
        put(path, "lesson_words_in_it", said[at]);
        put(path, "lesson_words_lead", said_lead[at]);
        put(path, "lesson_words_in_title", part_of(&words, &doc.title));
        put(path, "lesson_details_in_it", held[at]);
        put(path, "named_in_lesson", flag(is_named));
        put(path, &format!("is_{}", doc.kind_label()), 1.0);
        put(path, "is_none", 0.0);
    }
    put(NO_DOCUMENT, "is_none", 1.0);
    put(NO_DOCUMENT, "none_closest", highest(&close));
    put(NO_DOCUMENT, "none_most_words", highest(&said));
    put(NO_DOCUMENT, "none_most_details", highest(&held));
    found
}

pub fn placement_items(
    item_key: &str,
    revision: Option<i32>,
    text: &str,
    shown: &[GuidanceRow],
) -> Vec<Item> {
    let named = |key: &str, features: Features| {
        let item = Item::new(key, item_key).features(features);
        match revision {
            Some(revision) => item.revision(revision),
            None => item,
        }
    };
    let mut about_text = wording::features(text);
    about_text.insert(
        "documents_shown".to_owned(),
        json!(documents(shown).len() as f64),
    );
    let mut items = vec![
        named(HOME_KEY, about_text.clone()),
        named(PERSONA_KEY, about_text),
    ];
    if !documents(shown).is_empty() {
        items.push(named(COVERED_KEY, document_features(text, shown)));
    }
    items
}

pub fn neighbour_items(proposal: &str, rule: &str, neighbours: &[NeighbourLesson]) -> Vec<Item> {
    neighbours
        .iter()
        .map(|n| {
            Item::new(relation_key(n.id), keys::neighbour(proposal, n.id))
                .group(keys::family(n.id))
                .features(neighbour_features(rule, n))
        })
        .collect()
}

pub fn sources(neighbours: &[NeighbourLesson], shown: &[GuidanceRow]) -> Vec<SourceRef> {
    let stored = neighbours.iter().map(|n| SourceRef {
        happened_at: Some(n.created_at),
        ..lesson_source(n.id, None)
    });
    let read = documents(shown).into_iter().map(|d| SourceRef {
        kind: "document",
        id: d.reference.clone(),
        revision: None,
        happened_at: None,
        available_at: None,
    });
    stored.chain(read).collect()
}

struct Done {
    action: &'static str,
    effective: Option<&'static str>,
    held_back: Option<&'static str>,
}

fn done_about(decided: &CandidateDecision, verdict: &WriteTimeVerdict) -> Done {
    let code = decided.decision.code();
    if let WriteAction::Skip { target } = verdict.action {
        let is_the_twin = target == decided.lesson_id;
        return Done {
            action: if is_the_twin { code } else { NOTHING_DONE },
            effective: is_the_twin.then_some(code),
            held_back: (!is_the_twin).then_some(SKIPPED_FOR_ANOTHER),
        };
    }
    let planned = verdict
        .relations
        .iter()
        .find(|relation| relation.to_lesson_id == decided.lesson_id);
    match planned {
        Some(relation) if relation.evidence.get(WOULD_LOSE).is_some() => Done {
            action: LINKED_ONLY,
            effective: Some(code),
            held_back: Some(NOT_SAFE),
        },
        Some(_) => Done {
            action: code,
            effective: Some(code),
            held_back: None,
        },
        None => Done {
            action: NOTHING_DONE,
            effective: Some(Relation::Store.code()),
            held_back: (decided.decision != Relation::Store).then_some(NO_REPLACEMENT),
        },
    }
}

fn relation_effect(
    asked: &Asked,
    proposal: &str,
    decided: &CandidateDecision,
    verdict: &WriteTimeVerdict,
) -> ItemEffect {
    let key = relation_key(decided.lesson_id);
    let done = done_about(decided, verdict);
    let changed = asked
        .choice(&key)
        .is_some_and(|(chosen, _)| chosen != decided.decision.code());
    let mut effect = ItemEffect::new(key, STORED_AS, done.action);
    effect.effective = done.effective.map(Value::from);
    effect.overridden_by = done
        .held_back
        .or(changed.then_some(NOT_SAFE))
        .map(str::to_owned);
    effect.destination = Some(keys::neighbour(proposal, decided.lesson_id));
    effect
}

pub fn placement_effects(
    asked: &Asked,
    placed: Option<&Placement>,
    destination: &str,
) -> Vec<ItemEffect> {
    let used = |key: &str, taken: Option<&str>| {
        let (chosen, _) = asked.choice(key)?;
        let mut effect = ItemEffect::new(key, PLACED_AS, taken.unwrap_or(NOTHING_DONE));
        effect.effective = taken.map(Value::from);
        effect.overridden_by = taken
            .is_none_or(|taken| taken != chosen)
            .then(|| NOT_PLACED_THERE.to_owned());
        effect.destination = Some(destination.to_owned());
        Some(effect)
    };
    let home = placed.map(|placed| placed.home.code());
    let covered_by = placed.map(|placed| placed.covered_by.as_deref().unwrap_or(NO_DOCUMENT));
    let mut found: Vec<ItemEffect> = [used(HOME_KEY, home), used(COVERED_KEY, covered_by)]
        .into_iter()
        .flatten()
        .collect();
    let about_an_agent = asked
        .choice(HOME_KEY)
        .is_some_and(|(chosen, _)| chosen == Home::Agent.code());
    if let Some(placed) = placed
        && about_an_agent
        && asked.noul(PERSONA_KEY).is_some()
    {
        let mut effect = ItemEffect::new(PERSONA_KEY, PLACED_AS, placed.home.code());
        effect.effective = Some(json!(placed.home == Home::Agent));
        effect.destination = Some(destination.to_owned());
        found.push(effect);
    }
    found
}

pub fn effects(
    asked: &Asked,
    answer: &RelateAnswer,
    verdict: &WriteTimeVerdict,
    proposal: &str,
) -> Vec<ItemEffect> {
    let skipped = matches!(verdict.action, WriteAction::Skip { .. });
    let placed = (!skipped).then_some(&verdict.placement);
    answer
        .decisions
        .iter()
        .map(|decided| relation_effect(asked, proposal, decided, verdict))
        .chain(placement_effects(asked, placed, proposal))
        .collect()
}

#[cfg(test)]
#[path = "relate_items_tests.rs"]
mod tests;
