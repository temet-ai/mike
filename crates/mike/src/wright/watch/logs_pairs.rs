use std::collections::BTreeMap;
use std::time::Duration;

use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::logs_identity::{Groups, Identity, Key};
use super::logs_template::{TEMPLATE_VERSION, one_text, parts, similar, words_shared};
use crate::llm::decisions::point::{Decider, noul};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{self, ByRule, Delivery, ItemEffect, LEARNING, Trace, keys};
use crate::llm::decisions::{Answer, Question};
use crate::store::persistence::{PersistError, PersistHandle};

pub(crate) const SAME: &str = "same";
pub(crate) const CONSUMER: &str = "wright_log_groups";
pub(crate) const JOIN: &str = "join";
const NOTHING_DONE: &str = "none";
const KEPT_APART: &str = "kept_apart";
const JOINED_WITH_ANOTHER: &str = "joined_with_another";
const NO_TEXT_FOR_BOTH: &str = "no_text_for_both";
const MOST_PAIRS: usize = 20;
const JOINS_FROM: f64 = 0.8;
const EFFECTS_WAIT: Duration = Duration::from_secs(2);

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

fn is_sure(answer: &Answer) -> bool {
    answer.noul().is_some_and(|chance| chance >= JOINS_FROM)
}

pub(crate) fn effective(answers: &BTreeMap<String, Answer>, _ask: &Value) -> Option<String> {
    Some(is_sure(answers.get(SAME)?).to_string())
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

struct Pair<'a> {
    decider: &'a Decider,
    log_check: Uuid,
    held_back: Option<&'static str>,
    facts: Value,
    subject: DecisionSubject,
}

impl Pair<'_> {
    async fn is_one(&self) -> bool {
        let (facts, questions) = (&self.facts, &questions());
        let here = self
            .decider
            .answer_here(TEMPLATE_VERSION, (facts, questions), kept_apart);
        let fit = here.fit(SAME).filter(|_| !here.is_by_default());
        let score = fit.map_or(1.0, |fit| fit.confidence);
        let is_one = self.decider.applies() && fit.is_some_and(|fit| is_sure(&fit.answer));
        let joins = is_one && self.held_back.is_none();
        let asked =
            self.decider
                .record_here(TEMPLATE_VERSION, (facts, questions), &self.subject, &here);
        let effect = ItemEffect {
            effective: Some(json!(joins)),
            overridden_by: self.held_back.filter(|_| is_one).map(str::to_owned),
            destination: joins.then(|| destination(self.log_check)),
            ..ItemEffect::new(SAME, CONSUMER, if joins { JOIN } else { NOTHING_DONE })
        };
        let applied = if joins { "chosen" } else { NOTHING_DONE };
        let composed = asked.composed(json!({ "score": score }));
        self.decider
            .mark_items(&asked, composed, applied, &[effect])
            .await;
        joins
    }
}

fn text_of_both(a: &Key, b: &Key) -> Option<String> {
    let ((words_a, failure), (words_b, _)) = (parts(&a.1), parts(&b.1));
    let words = one_text(&[words_a, words_b].into_iter().collect())?;
    Some(format!("{words}{failure}"))
}

fn held_back(groups: &Groups<'_>, a: &Key, b: &Key) -> Option<&'static str> {
    if !(groups.contains_key(a) && groups.contains_key(b)) {
        return Some(JOINED_WITH_ANOTHER);
    }
    text_of_both(a, b).is_none().then_some(NO_TEXT_FOR_BOTH)
}

fn join(groups: &mut Groups<'_>, a: &Key, b: &Key) {
    let Some(text) = text_of_both(a, b) else {
        return;
    };
    let mut lines = groups.remove(a).unwrap_or_default();
    lines.extend(groups.remove(b).unwrap_or_default());
    let both = groups.entry((a.0.clone(), text)).or_default();
    both.extend(lines);
    both.sort_by_key(|line| line.at);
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
    for (a, b) in open_pairs(&groups) {
        let pair = Pair {
            decider,
            log_check,
            held_back: held_back(&groups, &a, &b),
            facts: facts(&a.0, &a.1, &b.1),
            subject: subject(&a.0, &a.1, &b.1),
        };
        if pair.is_one().await {
            join(&mut groups, &a, &b);
        }
    }
    groups
}

#[cfg(test)]
#[path = "logs_pairs_tests.rs"]
mod tests;
