use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;
use uuid::Uuid;

use super::numbers::{Placed, exposed, of_the_order, option_key};
use super::sources::{Behind, behind};
use crate::llm::decisions::deferred::Unrecorded;
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::learning::reading::THIS_QUESTION;
use crate::llm::decisions::likeness::with_numbers;
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ItemEffect, ItemTrace, Trace};
use crate::llm::decisions::{Answer, Question};
use crate::rerank_nightly::search_decide::{POINT, QUESTION_SET};
use crate::semantic::KnowledgeState;

pub const AXIS: &str = "used_result";
pub const CONSUMER: &str = "knowledge_search";
const ORDERED: &str = "ordered";
const NOTHING_DONE: &str = "none";
pub const WAITS_AT_MOST: Duration = Duration::from_millis(1_500);

pub fn subject_key(search: Uuid) -> String {
    format!("search:{search}")
}

pub fn item_key(of_search: &str) -> String {
    format!("{of_search}/{AXIS}")
}

fn question(placed: &[Placed]) -> Question {
    let options: Vec<(String, String)> = placed
        .iter()
        .enumerate()
        .map(|(at, result)| (option_key(at + 1), result.reference.clone()))
        .collect();
    let refs: Vec<(&str, &str)> = options
        .iter()
        .map(|(key, reference)| (key.as_str(), reference.as_str()))
        .collect();
    choice("Which of the results will the session use first?", &refs)
}

fn state(query: &str, placed: &[Placed]) -> Value {
    let results: Vec<Value> = placed.iter().map(Placed::as_logged).collect();
    json!({ "query": query, "results": results })
}

pub fn asked(query: &str, placed: &[Placed]) -> Value {
    json!({
        "state": state(query, placed),
        "questions": { AXIS: question(placed) },
        THIS_QUESTION: AXIS,
    })
}

fn facts(query: &str, placed: &[Placed]) -> Value {
    with_numbers(
        state(query, placed),
        vec![(AXIS.to_owned(), of_the_order(query, placed))],
    )
}

fn subject(search: Uuid, behind: Behind) -> DecisionSubject {
    let subject_key = subject_key(search);
    let item = ItemTrace::of(item_key(&subject_key));
    DecisionSubject {
        session_id: behind.asked_in,
        trace: Trace {
            subject_key: Some(subject_key),
            trigger: Some(CONSUMER),
            feature_version: Some("search_numbers_1".to_owned()),
            items: BTreeMap::from([(AXIS.to_owned(), item)]),
            sources: behind.sources,
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

type Chances = BTreeMap<String, f64>;

fn chances(asked: &Asked) -> Option<&Chances> {
    match asked.answers.get(AXIS)? {
        Answer::Choice { probabilities, .. } if !probabilities.is_empty() => Some(probabilities),
        _ => None,
    }
}

fn likeliest_first(chances: &Chances, offered: usize) -> Vec<usize> {
    let chance = |at: usize| chances.get(&option_key(at + 1)).copied();
    let mut order: Vec<usize> = (0..offered).collect();
    order.sort_by(|a, b| match (chance(*a), chance(*b)) {
        (Some(a), Some(b)) => b.total_cmp(&a),
        (a, b) => b.is_some().cmp(&a.is_some()),
    });
    order
}

fn reordered(page: Vec<Value>, order: &[usize]) -> Vec<Value> {
    let mut places: Vec<Option<Value>> = page.into_iter().map(Some).collect();
    let mut arranged: Vec<Value> = order
        .iter()
        .filter_map(|at| places.get_mut(*at)?.take())
        .collect();
    arranged.extend(places.into_iter().flatten());
    arranged
}

struct Search {
    id: Uuid,
    decider: Decider,
    caller: Option<Uuid>,
    placed: Vec<Placed>,
    facts: Value,
}

struct Heard {
    asked: Asked,
    pending: Option<Unrecorded>,
}

impl Search {
    async fn ask(&self) -> Heard {
        let started = Instant::now();
        let references: Vec<String> = self.placed.iter().map(|p| p.reference.clone()).collect();
        let shown = behind(self.decider.persist(), &references, self.caller);
        let shown = tokio::time::timeout(WAITS_AT_MOST, shown)
            .await
            .unwrap_or_else(|_| Behind::unread(&references));
        let left = WAITS_AT_MOST.saturating_sub(started.elapsed());
        let (asked, pending) = self
            .decider
            .clone()
            .inline_within(left)
            .ask_unrecorded(
                QUESTION_SET,
                self.facts.clone(),
                BTreeMap::from([(AXIS.to_owned(), question(&self.placed))]),
                subject(self.id, shown),
                json!({}),
            )
            .await;
        Heard { asked, pending }
    }

    fn effect(&self, order: Option<&[usize]>) -> ItemEffect {
        let first = order.and_then(|order| order.first()).map_or(1, |at| at + 1);
        ItemEffect {
            effective: Some(json!(option_key(first))),
            destination: order.map(|_| subject_key(self.id)),
            ..ItemEffect::new(AXIS, CONSUMER, applied(order))
        }
    }

    async fn record(self, heard: Heard, order: Option<Vec<usize>>) {
        let effect = [self.effect(order.as_deref())];
        let applied = applied(order.as_deref());
        let composed = heard.asked.composed(json!({ "order": order }));
        match heard.pending {
            Some(pending) => {
                pending.record_items(composed, applied, &effect).await;
            }
            None => {
                self.decider
                    .mark_items(&heard.asked, composed, applied, &effect)
                    .await;
            }
        }
    }
}

fn applied(order: Option<&[usize]>) -> &'static str {
    if order.is_some() {
        ORDERED
    } else {
        NOTHING_DONE
    }
}

fn search_of(
    env: Option<&DecisionEnv>,
    (query, caller): (&str, Option<Uuid>),
    items: &[Value],
) -> Option<Search> {
    let decider = env?.decider(POINT)?;
    let placed: Vec<Placed> = items
        .iter()
        .map(Placed::of_answer)
        .collect::<Option<Vec<_>>>()
        .map(exposed)
        .filter(|placed| placed.len() > 1)?;
    Some(Search {
        id: Uuid::new_v4(),
        decider,
        caller,
        facts: facts(query, &placed),
        placed,
    })
}

pub async fn by_expected_use(
    state: &KnowledgeState,
    asked: (&str, Option<Uuid>),
    answer: &mut Value,
) -> Option<Uuid> {
    let items = answer.get_mut("items")?.as_array_mut()?;
    let search = search_of(state.decision_env().as_ref(), asked, items)?;
    let id = search.id;
    if !search.decider.applies() {
        state.tracker.spawn(async move {
            let heard = search.ask().await;
            search.record(heard, None).await;
        });
        return Some(id);
    }
    let heard = crate::metrics::time_phase("search_order_wait", search.ask()).await;
    let order = chances(&heard.asked).map(|by| likeliest_first(by, search.placed.len()));
    if let Some(order) = &order {
        *items = reordered(std::mem::take(items), order);
    }
    state.tracker.spawn(search.record(heard, order));
    Some(id)
}

#[cfg(test)]
#[path = "used_order_tests.rs"]
mod tests;
