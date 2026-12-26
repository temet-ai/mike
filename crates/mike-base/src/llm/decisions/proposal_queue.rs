use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

use dashmap::{DashMap, DashSet};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::env::{DecisionEnv, Pace};
use super::learning::reading::THIS_QUESTION;
use super::learning::replay::Composer;
use super::point::{Asked, Decider, choice, record_outcome};
use super::record::DecisionSubject;
use super::trace::{ItemEffect, ItemTrace, LEARNING, Trace};
use super::{Answer, Question};
use crate::store::persistence::PersistHandle;
pub use list::{Place, Shown, Verdict, arrange, spawn_record, visible_guesses};

pub const POINT: &str = "proposal_order";
#[path = "proposal_list.rs"]
pub mod list;

pub const QUESTION_SET: &str = "proposal_order_v1";
const CONSUMER: &str = "proposal_list";
const RANKED: &str = "ranked";
const GROUP: usize = 5;
const MAX_CALLS: usize = 4;
const ACCEPT: &str = "accept";
const REUSE_WITHIN: Duration = Duration::from_secs(24 * 60 * 60);

const OUTCOMES: &[(&str, &str)] = &[
    (ACCEPT, "the operator will accept the proposal as written"),
    ("reject", "the operator will reject the proposal"),
    (
        "duplicate",
        "the proposal repeats something the project already has",
    ),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    pub accept: f64,
    pub top: String,
    pub record_id: Option<i64>,
    pub attempt_id: Option<Uuid>,
    pub item: Value,
    pub asker: String,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub key: String,
    pub question_key: String,
    pub label: &'static str,
    pub item: Value,
}

static GUESSES: LazyLock<DashMap<String, Guess>> = LazyLock::new(DashMap::new);
static FILLING: LazyLock<DashSet<String>> = LazyLock::new(DashSet::new);

pub fn questions(group: &[&Candidate]) -> BTreeMap<String, Question> {
    group
        .iter()
        .map(|c| {
            (
                c.question_key.clone(),
                choice(
                    &format!(
                        "Will the operator accept, reject or call a duplicate {} {}?",
                        c.label,
                        c.item.get("id").map(Value::to_string).unwrap_or_default()
                    ),
                    OUTCOMES,
                ),
            )
        })
        .collect()
}

pub fn state(group: &[&Candidate]) -> Value {
    json!({ "proposals": group.iter().map(|c| c.item.clone()).collect::<Vec<_>>() })
}

fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::Bool(yes) => Some(f64::from(u8::from(*yes))),
        Value::Array(list) => Some(list.len() as f64),
        _ => None,
    }
}

fn is_a_category(text: &str) -> bool {
    text.len() <= 24
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c == '_' || c == '-')
}

pub fn features(candidate: &Candidate) -> Map<String, Value> {
    let mut found = Map::new();
    let fields = candidate.item.as_object().into_iter().flatten();
    for (name, value) in fields.filter(|(name, _)| name.as_str() != "id") {
        match value.as_str() {
            Some(text) if is_a_category(text) && name != "topic" => {
                found.insert(format!("{name}={text}"), json!(1.0));
            }
            Some(text) => {
                found.insert(format!("{name}_chars"), json!(text.chars().count() as f64));
            }
            None => {
                let number = number_of(value);
                found.insert(
                    format!("{name}_given"),
                    json!(f64::from(u8::from(number.is_some()))),
                );
                found.insert(name.clone(), json!(number.unwrap_or(0.0)));
            }
        }
    }
    found
}

pub fn learning_state(group: &[&Candidate]) -> Value {
    let mut state = state(group);
    let numbers: Map<String, Value> = group
        .iter()
        .map(|c| (c.question_key.clone(), Value::Object(features(c))))
        .collect();
    if let Some(facts) = state.as_object_mut() {
        facts.insert(LEARNING.to_owned(), Value::Object(numbers));
    }
    state
}

fn item_key(candidate: &Candidate) -> String {
    format!("review:{}", candidate.key)
}

fn subject(group: &[&Candidate]) -> DecisionSubject {
    let items = group
        .iter()
        .map(|c| (c.question_key.clone(), ItemTrace::of(item_key(c))))
        .collect();
    DecisionSubject {
        trace: Trace {
            items,
            feature_version: Some("proposal_features_v1".to_owned()),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

fn effects(group: &[&Candidate], guesses: &[(String, f64, String)]) -> Vec<ItemEffect> {
    group
        .iter()
        .filter_map(|c| {
            let (_, _, top) = guesses.iter().find(|(key, ..)| *key == c.key)?;
            let mut effect = ItemEffect::new(c.question_key.clone(), CONSUMER, RANKED);
            effect.effective = Some(json!(top));
            effect.destination = Some(item_key(c));
            Some(effect)
        })
        .collect()
}

fn asker(decider: &Decider) -> String {
    format!("{QUESTION_SET}/{}", decider.answerer_revision(QUESTION_SET))
}

fn one_answerer(decider: &Decider, list: &[Candidate]) -> Decider {
    let all: Vec<&Candidate> = list.iter().collect();
    let calls: Vec<(Value, BTreeMap<String, Question>)> = all
        .chunks(GROUP)
        .map(|group| (learning_state(group), questions(group)))
        .collect();
    let calls = calls.iter().map(|(state, questions)| (state, questions));
    decider.one_answerer(QUESTION_SET, calls)
}

fn accept_probability(answer: &Answer) -> Option<(f64, String)> {
    let Answer::Choice {
        choice,
        probabilities,
        confidence,
    } = answer
    else {
        return None;
    };
    let top = probabilities.get(choice).copied().or(*confidence)?;
    let accept = probabilities
        .get(ACCEPT)
        .copied()
        .unwrap_or(if choice == ACCEPT { top } else { 0.0 });
    Some((accept, choice.clone()))
}

pub fn effective(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let this = ask.get(THIS_QUESTION)?.as_str()?;
    accept_probability(answers.get(this)?).map(|(_, top)| top)
}

pub fn composers() -> Vec<Composer> {
    vec![Composer {
        point: POINT,
        axis: "*",
        version: 1,
        effective,
    }]
}

pub fn compose(asked: &Asked, group: &[&Candidate]) -> Vec<(String, f64, String)> {
    if asked.failed() {
        return Vec::new();
    }
    group
        .iter()
        .filter_map(|c| {
            let answer = asked.answers.get(&c.question_key)?;
            let (accept, top) = accept_probability(answer)?;
            Some((c.key.clone(), accept, top))
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Suggested {
    pub accept: BTreeMap<i64, f64>,
    pub attempts: BTreeMap<i64, Uuid>,
}

fn in_force(decider: &Decider, candidates: &[Candidate]) -> Suggested {
    let mut found = Suggested::default();
    for candidate in candidates.iter().filter(|c| is_fresh(decider, c)) {
        let id = candidate.key.rsplit(':').next().map(str::parse::<i64>);
        let (Some(Ok(id)), Some(guess)) = (id, GUESSES.get(&candidate.key)) else {
            continue;
        };
        found.accept.insert(id, guess.accept);
        found.attempts.extend(guess.attempt_id.map(|a| (id, a)));
    }
    found
}

pub fn cached(env: Option<&DecisionEnv>, candidates: &[Candidate]) -> Suggested {
    env.and_then(|env| env.decider(POINT))
        .filter(Decider::applies)
        .map(|decider| in_force(&one_answerer(&decider, candidates), candidates))
        .unwrap_or_default()
}

fn is_fresh(decider: &Decider, candidate: &Candidate) -> bool {
    GUESSES
        .get(&candidate.key)
        .is_some_and(|guess| guess.item == candidate.item && guess.asker == asker(decider))
}

pub fn spawn_fill(env: Option<DecisionEnv>, candidates: Vec<Candidate>) {
    let Some(decider) = env.and_then(|env| env.decider(POINT)) else {
        return;
    };
    let decider = one_answerer(&decider, &candidates);
    let fresh: Vec<Candidate> = candidates
        .into_iter()
        .filter(|c| !is_fresh(&decider, c) && FILLING.insert(c.key.clone()))
        .take(GROUP * MAX_CALLS)
        .collect();
    if fresh.is_empty() {
        return;
    }
    tokio::spawn(async move {
        fill(&decider, &fresh).await;
        for c in &fresh {
            FILLING.remove(&c.key);
        }
    });
}

fn confidence_score(guesses: &[(String, f64, String)]) -> f64 {
    if guesses.is_empty() {
        return 0.0;
    }
    guesses.iter().map(|(_, a, _)| a.max(1.0 - a)).sum::<f64>() / guesses.len() as f64
}

fn keep(
    decider: &Decider,
    asked: &Asked,
    group: &[&Candidate],
    guesses: Vec<(String, f64, String)>,
) {
    if !decider.applies() {
        return;
    }
    for (key, accept, top) in guesses {
        let Some(candidate) = group.iter().find(|c| c.key == key) else {
            continue;
        };
        GUESSES.insert(
            key,
            Guess {
                accept,
                top,
                record_id: asked.record_id.or(asked.reused_record_id),
                attempt_id: asked.attempt_id,
                item: candidate.item.clone(),
                asker: asker(decider),
            },
        );
    }
}

async fn reused(decider: &Decider, group: &[&Candidate]) -> bool {
    let subject = subject(group);
    let state = learning_state(group);
    let asked = decider
        .reuse(
            QUESTION_SET,
            &state,
            &questions(group),
            &subject,
            REUSE_WITHIN,
        )
        .await;
    let Some(asked) = asked else {
        return false;
    };
    let guesses = compose(&asked, group);
    if guesses.len() < group.len() {
        return false;
    }
    let effects = effects(group, &guesses);
    decider
        .mark_items(&asked, json!({}), "ordered", &effects)
        .await;
    keep(decider, &asked, group, guesses);
    true
}

async fn fill(decider: &Decider, candidates: &[Candidate]) {
    let all: Vec<&Candidate> = candidates.iter().collect();
    let mut pace = Pace::new(MAX_CALLS);
    for group in all.chunks(GROUP) {
        if reused(decider, group).await {
            continue;
        }
        if !pace.may_ask() {
            break;
        }
        let asked = decider
            .ask(
                QUESTION_SET,
                learning_state(group),
                questions(group),
                subject(group),
                json!({}),
            )
            .await;
        pace.spent(&asked);
        let guesses = compose(&asked, group);
        let orders = decider.applies() && !guesses.is_empty();
        let applied = if orders { "ordered" } else { "none" };
        let effects = if orders {
            effects(group, &guesses)
        } else {
            Vec::new()
        };
        let composed = asked.composed(json!({ "score": confidence_score(&guesses) }));
        decider
            .mark_items(&asked, composed, applied, &effects)
            .await;
        keep(decider, &asked, group, guesses);
    }
}

pub fn label_for(top: &str, accepted: bool) -> &'static str {
    if (top == ACCEPT) == accepted {
        "right"
    } else {
        "wrong"
    }
}

pub struct Decided<'a> {
    pub kind: &'a str,
    pub id: i64,
    pub question_key: &'a str,
    pub verdict: Verdict,
    pub label_source: &'a str,
}

pub async fn record_operator_decision(persist: &PersistHandle, decided: Decided<'_>) {
    let Decided {
        kind,
        id,
        question_key,
        verdict,
        label_source,
    } = decided;
    let axis = super::trace::keys::axis(question_key);
    if let Err(error) = list::observe_decision(persist, (kind, id), &axis, verdict).await {
        tracing::warn!(%error, kind, id, "proposals: the decision could not be kept as evidence");
    }
    let Some((_, guess)) = GUESSES.remove(&format!("{kind}:{id}")) else {
        return;
    };
    let Some(record_id) = guess.record_id else {
        return;
    };
    let evidence = json!({
        "id": id,
        "accepted": verdict.accepted(),
        "decision": verdict.option(),
        "predicted": guess.top,
    });
    let label = label_for(&guess.top, verdict.accepted());
    record_outcome(persist, record_id, label, label_source, evidence).await;
}

#[cfg(test)]
#[path = "proposal_queue_fitted_tests.rs"]
mod fitted_tests;
#[cfg(test)]
#[path = "proposal_queue_tests.rs"]
mod tests;
