use std::collections::HashMap;

use serde_json::json;
use uuid::Uuid;

use super::purpose::{Known, MEANING, SAME_NAME, SHARED_WORDS, kept_apart, shares_a_word, words};
use super::purpose_pick::{MIN_SURE, question_key};
use super::topics::normalise_topic;
use crate::lesson_evidence::asking::{Features, Item};
use crate::lesson_evidence::pair::{PairText, features as pair_features};
use crate::lesson_evidence::{keys, text::share};
use crate::store::persistence::lessons::placement::SkillPurpose;
use crate::store::persistence::lessons::topic_merges::PlannedMerge;

pub const MAX_CANDIDATES: usize = 4;

pub type Samples = HashMap<(i64, String), Vec<String>>;

#[derive(Debug, Clone, PartialEq)]
pub struct Same {
    pub topic: String,
    pub probability: f64,
    pub attempt_id: Option<Uuid>,
}

pub fn may_merge(topic: &SkillPurpose, survivor: &SkillPurpose) -> bool {
    !(topic.shipped && survivor.shipped)
}

pub fn candidates_for<'a>(
    known: &Known,
    survivors: &[&'a SkillPurpose],
    topic: &SkillPurpose,
) -> Vec<&'a SkillPurpose> {
    let project = topic.project_id;
    let mut found: Vec<(&'a SkillPurpose, f64)> = survivors
        .iter()
        .copied()
        .filter(|s| !kept_apart(&known.apart, project, &s.topic, &topic.topic))
        .map(|s| (s, known.distance(project, &s.topic, &topic.topic)))
        .filter(|(s, distance)| distance.is_some() || shares_a_word(&s.topic, &topic.topic))
        .map(|(s, distance)| (s, distance.unwrap_or(f64::INFINITY)))
        .collect();
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    found
        .into_iter()
        .take(MAX_CANDIDATES)
        .map(|(s, _)| s)
        .collect()
}

pub fn same_name(one: &SkillPurpose, other: &SkillPurpose) -> bool {
    let name = normalise_topic(&one.topic);
    name.is_some() && name == normalise_topic(&other.topic)
}

fn features(
    known: &Known,
    (topic, samples): (&SkillPurpose, &Samples),
    candidate: &SkillPurpose,
) -> Features {
    let text = |purpose: &SkillPurpose| {
        samples
            .get(&(purpose.project_id, purpose.topic.clone()))
            .map(|lines| lines.join("\n"))
            .unwrap_or_default()
    };
    let mut found = pair_features(&PairText {
        newer: &text(topic),
        older: &text(candidate),
    });
    let (one, other) = (words(&topic.topic), words(&candidate.topic));
    let near = known.distance(topic.project_id, &topic.topic, &candidate.topic);
    let count = |n: i64| (1.0 + n.max(0) as f64).ln();
    let numbers = [
        (
            "names_overlap",
            share(one.intersection(&other).count(), one.union(&other).count()),
        ),
        ("closeness", near.map_or(0.0, |d| 1.0 - d)),
        (
            "lessons_smaller",
            count(topic.lessons.min(candidate.lessons)),
        ),
        (
            "lessons_larger",
            count(topic.lessons.max(candidate.lessons)),
        ),
        (
            "both_have_a_skill",
            f64::from(u8::from(topic.shipped && candidate.shipped)),
        ),
    ];
    found.extend(
        numbers
            .into_iter()
            .map(|(name, value)| (name.to_owned(), json!(value))),
    );
    found
}

pub fn items(
    known: &Known,
    (topic, samples): (&SkillPurpose, &Samples),
    candidates: &[&SkillPurpose],
) -> Vec<Item> {
    candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| {
            Item::new(
                question_key(index),
                keys::topics(topic.project_id, &topic.topic, &candidate.topic),
            )
            .revision(format!("{}+{}", topic.lessons, candidate.lessons))
            .features(features(known, (topic, samples), candidate))
        })
        .collect()
}

pub fn merge(
    known: &Known,
    topic: &SkillPurpose,
    survivor: &SkillPurpose,
    same: &Same,
) -> PlannedMerge {
    let near = known.distance(topic.project_id, &topic.topic, &survivor.topic);
    let by_name = shares_a_word(&topic.topic, &survivor.topic);
    PlannedMerge {
        from: topic.topic.clone(),
        to: survivor.topic.clone(),
        found_by: match near {
            _ if same_name(topic, survivor) => SAME_NAME,
            Some(_) if !by_name => MEANING,
            _ => SHARED_WORDS,
        },
        probability: Some(same.probability),
        attempt_id: same.attempt_id,
        sure: same.probability >= MIN_SURE && may_merge(topic, survivor),
    }
}

#[cfg(test)]
#[path = "topic_pairs_tests.rs"]
mod tests;
