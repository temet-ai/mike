use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::logs_identity::{Groups, Identity, Key};
use super::logs_template::{TEMPLATE_VERSION, parts, similar, words_shared};
use crate::llm::decisions::point::{Decider, noul};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ByRule, ItemEffect, LEARNING, Trace, keys};
use crate::llm::decisions::{Answer, Question};

pub(crate) const SAME: &str = "same";
pub(crate) const CONSUMER: &str = "wright_log_groups";
const NOTHING_DONE: &str = "none";
const KEPT_APART: &str = "kept_apart";
const MOST_PAIRS: usize = 20;

pub(crate) fn numbers(a: &str, b: &str) -> Value {
    let (left, right) = (parts(a).0, parts(b).0);
    let (one, other): (Vec<&str>, Vec<&str>) = (
        left.split_whitespace().collect(),
        right.split_whitespace().collect(),
    );
    let (short, long) = (
        one.len().min(other.len()).max(1),
        one.len().max(other.len()).max(1),
    );
    let in_place = one.iter().zip(&other).filter(|(a, b)| a == b).count();
    let at_the_start = one.iter().zip(&other).take_while(|(a, b)| a == b).count();
    let at_the_end = one
        .iter()
        .rev()
        .zip(other.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let share = |part: usize, whole: usize| part as f64 / whole as f64;
    json!({
        "words_shared": words_shared(left, right),
        "words_in_place": share(in_place, long),
        "same_start": share(at_the_start, long),
        "same_end": share(at_the_end, long),
        "length_ratio": share(short, long),
        "words": (long as f64).ln_1p(),
        "names_a_failure": f64::from(u8::from(!parts(a).1.is_empty())),
    })
}

pub(crate) fn pair_key(target: &str, a: &str, b: &str) -> String {
    let (first, second) = if a <= b { (a, b) } else { (b, a) };
    format!("pair:{}", keys::hash_of(&json!([target, first, second])))
}

pub(crate) fn may_be_one(a: &str, b: &str) -> bool {
    let (left, right) = (parts(a), parts(b));
    left.1 == right.1 && similar(left.0, right.0)
}

fn questions() -> BTreeMap<String, Question> {
    BTreeMap::from([(
        SAME.to_owned(),
        noul(
            "Do `line_a` and `line_b` report the same problem?",
            "The same statement and failure; only names, numbers or identifiers differ",
            "Two statements, or two kinds of failure",
        ),
    )])
}

fn facts(target: &str, a: &str, b: &str) -> Value {
    json!({
        "target": target,
        "line_a": a,
        "line_b": b,
        LEARNING: { SAME: numbers(a, b) },
    })
}

fn subject(target: &str, a: &str, b: &str) -> DecisionSubject {
    DecisionSubject {
        trace: Trace {
            subject_key: Some(pair_key(target, a, b)),
            group_key: Some(format!("log:{target}")),
            feature_version: Some(TEMPLATE_VERSION.to_owned()),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

fn open_pairs(groups: &Groups<'_>) -> Vec<(Key, Key)> {
    let without_site: Vec<&Key> = groups
        .iter()
        .filter(|(_, lines)| lines.iter().all(|line| Identity::of(line).site.is_none()))
        .map(|(key, _)| key)
        .collect();
    without_site
        .iter()
        .enumerate()
        .flat_map(|(at, a)| without_site[at + 1..].iter().map(move |b| (*a, *b)))
        .filter(|(a, b)| a.0 == b.0 && may_be_one(&a.1, &b.1))
        .take(MOST_PAIRS)
        .map(|(a, b)| (a.clone(), b.clone()))
        .collect()
}

fn kept_apart() -> ByRule {
    let apart = Answer::Noul {
        noul: 0.0,
        confidence: None,
    };
    ByRule {
        rule: KEPT_APART,
        answers: BTreeMap::from([(SAME.to_owned(), apart)]),
    }
}

pub(crate) async fn note_open(decider: &Decider, groups: &Groups<'_>) {
    let questions = questions();
    for (a, b) in open_pairs(groups) {
        let asked = decider.answer_by_default(
            TEMPLATE_VERSION,
            (&facts(&a.0, &a.1, &b.1), &questions),
            &subject(&a.0, &a.1, &b.1),
            kept_apart,
        );
        let effect = ItemEffect {
            effective: Some(json!(false)),
            ..ItemEffect::new(SAME, CONSUMER, NOTHING_DONE)
        };
        let composed = asked.composed(json!({ "score": 1.0 }));
        decider
            .mark_items(&asked, composed, NOTHING_DONE, &[effect])
            .await;
    }
}

#[cfg(test)]
#[path = "logs_pairs_tests.rs"]
mod tests;
