use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::logs_identity::{Groups, Identity, Key};
use super::logs_template::{TEMPLATE_VERSION, one_text, parts, similar, words_shared};
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::remembered::{Answerer, Remembered};
use crate::llm::decisions::trace::{self, Delivery, ItemEffect, LEARNING, Trace, keys};
use crate::store::persistence::{PersistError, PersistHandle};

pub(crate) const SAME: &str = "same";
pub(crate) const CONSUMER: &str = "wright_log_groups";
pub(crate) const JOIN: &str = "join";
const NOTHING_DONE: &str = "none";
const MOST_PAIRS: usize = 20;
const JOINS_FROM: f64 = 0.8;
const EFFECTS_WAIT: Duration = Duration::from_secs(2);
const STAYS_GOOD_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const MOST_REMEMBERED: usize = 1_024;

static KNOWN: LazyLock<Remembered<String, Option<f64>>> =
    LazyLock::new(|| Remembered::new(MOST_REMEMBERED));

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

fn text_of_both(a: &Key, b: &Key) -> Option<String> {
    let ((words_a, failure), (words_b, _)) = (parts(&a.1), parts(&b.1));
    let words = one_text(&[words_a, words_b].into_iter().collect())?;
    Some(format!("{words}{failure}"))
}

#[derive(Default)]
struct Places(BTreeMap<Key, Key>);

impl Places {
    fn of(&self, key: &Key) -> Key {
        let mut at = key;
        while let Some(next) = self.0.get(at) {
            at = next;
        }
        at.clone()
    }

    fn join(&mut self, groups: &mut Groups<'_>, (a, b): (Key, Key), text: String) {
        let both = self.of(&(a.0.clone(), text));
        let mut lines = groups.remove(&a).unwrap_or_default();
        lines.extend(groups.remove(&b).unwrap_or_default());
        let joined = groups.entry(both.clone()).or_default();
        joined.extend(lines);
        joined.sort_by_key(|line| line.at);
        for moved in [a, b] {
            if moved != both {
                self.0.insert(moved, both.clone());
            }
        }
    }
}

struct Pair<'a> {
    decider: &'a Decider,
    by: &'a Answerer,
    log_check: Uuid,
    facts: Value,
    subject: DecisionSubject,
    key: String,
}

impl Pair<'_> {
    async fn known(&self) -> Option<Option<f64>> {
        if let Some(chance) = KNOWN.get(self.by, &self.key) {
            return Some(chance);
        }
        let (facts, questions) = (&self.facts, &questions());
        let asked = self
            .decider
            .reuse(
                TEMPLATE_VERSION,
                facts,
                questions,
                &self.subject,
                STAYS_GOOD_FOR,
            )
            .await?;
        Some(self.heard(&asked).await)
    }

    async fn asked(&self) -> Option<Option<f64>> {
        let asked = self
            .decider
            .ask(
                TEMPLATE_VERSION,
                self.facts.clone(),
                questions(),
                self.subject.clone(),
                json!({ "joins_from": JOINS_FROM }),
            )
            .await;
        let chance = self.heard(&asked).await;
        (!asked.next_would_fail()).then_some(chance)
    }

    async fn heard(&self, asked: &Asked) -> Option<f64> {
        let chance = asked.noul(SAME);
        let joins = joins(self.decider, chance);
        let action = if joins { JOIN } else { NOTHING_DONE };
        let effect = ItemEffect {
            effective: Some(json!(joins)),
            destination: joins.then(|| destination(self.log_check)),
            ..ItemEffect::new(SAME, CONSUMER, action)
        };
        let applied = if joins { "chosen" } else { NOTHING_DONE };
        let composed = asked.composed(json!({ "score": chance }));
        self.decider
            .mark_items(asked, composed, applied, &[effect])
            .await;
        if !asked.next_would_fail() {
            KNOWN.put(self.by, self.key.clone(), chance);
        }
        chance
    }
}

fn joins(decider: &Decider, chance: Option<f64>) -> bool {
    decider.applies() && chance.is_some_and(|chance| chance >= JOINS_FROM)
}

fn destination(log_check: Uuid) -> String {
    format!("log_check:{log_check}")
}

pub(crate) async fn confirm_joined(
    persist: &PersistHandle,
    log_check: Uuid,
    run_id: i64,
) -> Result<u64, PersistError> {
    trace::settled_within(persist, EFFECTS_WAIT).await;
    let receipt = format!("check_run:{run_id}");
    let arrived = Delivery::arrived(CONSUMER, destination(log_check), receipt, Utc::now());
    trace::confirm(persist, &[arrived]).await
}

pub(crate) async fn joined<'a>(
    decider: &Decider,
    mut groups: Groups<'a>,
    log_check: Uuid,
) -> Groups<'a> {
    let by = decider.answerer(TEMPLATE_VERSION);
    let mut places = Places::default();
    let mut is_reached = true;
    for (a, b) in open_pairs(&groups) {
        let now = (places.of(&a), places.of(&b));
        let Some(text) = text_of_both(&now.0, &now.1) else {
            continue;
        };
        let pair = Pair {
            decider,
            by: &by,
            log_check,
            facts: facts(&a.0, &a.1, &b.1),
            subject: subject(&a.0, &a.1, &b.1),
            key: pair_key(&a.0, &a.1, &b.1),
        };
        let mut said = pair.known().await;
        if said.is_none() && is_reached {
            said = pair.asked().await;
            is_reached = said.is_some();
        }
        if joins(decider, said.flatten()) {
            places.join(&mut groups, now, text);
        }
    }
    groups
}

#[cfg(test)]
#[path = "logs_pairs_tests.rs"]
mod tests;
