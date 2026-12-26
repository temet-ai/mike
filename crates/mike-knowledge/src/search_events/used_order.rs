use std::collections::BTreeMap;

use serde_json::{Value, json};
use uuid::Uuid;

use super::numbers::{Placed, exposed, of_the_order, option_key};
use super::sources::{Behind, behind};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::learning::Learned;
use crate::llm::decisions::likeness::with_numbers;
use crate::llm::decisions::point::{Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{AnsweredHere, ByRule, ItemEffect, ItemTrace, Trace};
use crate::llm::decisions::{Answer, Question};
use crate::rerank_nightly::search_decide::{POINT, QUESTION_SET};
use crate::semantic::KnowledgeState;

pub const AXIS: &str = "used_result";
pub const CONSUMER: &str = "knowledge_search";
const SEARCH_ORDER: &str = "search_order";
const NOTHING_DONE: &str = "none";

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

fn facts(query: &str, placed: &[Placed]) -> Value {
    let results: Vec<Value> = placed.iter().map(Placed::as_logged).collect();
    with_numbers(
        json!({ "query": query, "results": results }),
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

fn in_the_order_of_the_search() -> ByRule {
    let first = Answer::Choice {
        choice: option_key(1),
        probabilities: BTreeMap::new(),
        confidence: None,
    };
    ByRule {
        rule: SEARCH_ORDER,
        answers: BTreeMap::from([(AXIS.to_owned(), first)]),
    }
}

fn kept_because(learned: Option<&Learned>, applies: bool) -> Option<&'static str> {
    match (applies, learned.map(|by| by.decides)) {
        (_, None) => Some(SEARCH_ORDER),
        (false, Some(_)) => Some("shadow"),
        (true, Some(false)) => Some("not_sure_enough"),
        (true, Some(true)) => None,
    }
}

fn effect(search: Uuid, learned: Option<&Learned>, kept: Option<&str>) -> ItemEffect {
    let moved = learned.filter(|_| kept.is_none());
    let action = if moved.is_some() {
        "ordered"
    } else {
        NOTHING_DONE
    };
    let mut effect = ItemEffect::new(AXIS, CONSUMER, action);
    effect.effective = Some(moved.map_or_else(|| json!(option_key(1)), |by| json!(by.text)));
    effect.overridden_by = learned.and(kept).map(str::to_owned);
    effect.destination = moved.map(|_| subject_key(search));
    effect
}

pub struct Ordered {
    search: Uuid,
    decider: Decider,
    caller: Option<Uuid>,
    references: Vec<String>,
    facts: Value,
    questions: BTreeMap<String, Question>,
    answered: AnsweredHere,
    kept: Option<&'static str>,
}

impl Ordered {
    fn learned(&self) -> Option<&Learned> {
        self.answered.fit(AXIS)
    }

    async fn note(self) {
        let behind = behind(self.decider.persist(), &self.references, self.caller).await;
        let facts = (&self.facts, &self.questions);
        let about = subject(self.search, behind);
        let done = self
            .decider
            .record_here(QUESTION_SET, facts, &about, &self.answered);
        let applied = if self.kept.is_none() {
            "chosen"
        } else {
            NOTHING_DONE
        };
        let score = self.learned().map_or(1.0, |by| by.confidence);
        let composed = done.composed(json!({ "score": score }));
        let effect = effect(self.search, self.learned(), self.kept);
        self.decider
            .mark_items(&done, composed, applied, &[effect])
            .await;
    }

    pub fn record(self, state: &KnowledgeState) -> Uuid {
        let search = self.search;
        state.tracker.spawn(self.note());
        search
    }
}

pub fn by_expected_use(
    env: Option<&DecisionEnv>,
    (query, caller): (&str, Option<Uuid>),
    answer: &mut Value,
) -> Option<Ordered> {
    let decider = env?.decider(POINT)?;
    let items = answer.get_mut("items")?.as_array_mut()?;
    let placed: Vec<Placed> = items
        .iter()
        .map(Placed::of_answer)
        .collect::<Option<Vec<_>>>()
        .map(exposed)
        .filter(|placed| placed.len() > 1)?;
    let facts = facts(query, &placed);
    let questions = BTreeMap::from([(AXIS.to_owned(), question(&placed))]);
    let answered = decider.answer_here(
        QUESTION_SET,
        (&facts, &questions),
        in_the_order_of_the_search,
    );
    let learned = answered.fit(AXIS);
    let kept = kept_because(learned, decider.applies());
    if let (Some(by), None) = (learned, kept) {
        *items = reordered(std::mem::take(items), placed.len(), &by.chances);
    }
    Some(Ordered {
        search: Uuid::new_v4(),
        decider,
        caller,
        references: placed.iter().map(|p| p.reference.clone()).collect(),
        facts,
        questions,
        answered,
        kept,
    })
}

fn reordered(page: Vec<Value>, offered: usize, chances: &BTreeMap<String, f64>) -> Vec<Value> {
    let chance = |at: usize| chances.get(&option_key(at + 1)).copied().unwrap_or(0.0);
    let mut order: Vec<usize> = (0..offered).collect();
    order.sort_by(|a, b| chance(*b).total_cmp(&chance(*a)).then(a.cmp(b)));
    let mut places: Vec<Option<Value>> = page.into_iter().map(Some).collect();
    let mut arranged: Vec<Value> = order
        .into_iter()
        .filter_map(|at| places.get_mut(at)?.take())
        .collect();
    arranged.extend(places.into_iter().flatten());
    arranged
}

#[cfg(test)]
#[path = "used_order_tests.rs"]
mod tests;
