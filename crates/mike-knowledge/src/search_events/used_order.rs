use std::collections::BTreeMap;

use serde_json::{Value, json};
use uuid::Uuid;

use super::numbers::{Placed, exposed, of_the_order, option_key};
use super::sources::{Behind, behind};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::likeness::with_numbers;
use crate::llm::decisions::point::{Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ByRule, ItemEffect, ItemTrace, Trace};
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

pub struct Ordered {
    search: Uuid,
    decider: Decider,
    caller: Option<Uuid>,
    references: Vec<String>,
    facts: Value,
    questions: BTreeMap<String, Question>,
}

fn effect() -> ItemEffect {
    ItemEffect {
        effective: Some(json!(option_key(1))),
        ..ItemEffect::new(AXIS, CONSUMER, NOTHING_DONE)
    }
}

impl Ordered {
    async fn note(self) {
        let behind = behind(self.decider.persist(), &self.references, self.caller).await;
        let done = self.decider.answer_by_default(
            QUESTION_SET,
            (&self.facts, &self.questions),
            &subject(self.search, behind),
            in_the_order_of_the_search,
        );
        let composed = done.composed(json!({ "score": 1.0 }));
        self.decider
            .mark_items(&done, composed, NOTHING_DONE, &[effect()])
            .await;
    }

    pub fn record(self, state: &KnowledgeState) -> Uuid {
        let search = self.search;
        state.tracker.spawn(self.note());
        search
    }
}

pub fn as_shown(
    env: Option<&DecisionEnv>,
    (query, caller): (&str, Option<Uuid>),
    answer: &Value,
) -> Option<Ordered> {
    let decider = env?.decider(POINT)?;
    let items = answer.get("items")?.as_array()?;
    let placed: Vec<Placed> = items
        .iter()
        .map(Placed::of_answer)
        .collect::<Option<Vec<_>>>()
        .map(exposed)
        .filter(|placed| placed.len() > 1)?;
    Some(Ordered {
        search: Uuid::new_v4(),
        decider,
        caller,
        references: placed.iter().map(|p| p.reference.clone()).collect(),
        facts: facts(query, &placed),
        questions: BTreeMap::from([(AXIS.to_owned(), question(&placed))]),
    })
}

#[cfg(test)]
#[path = "used_order_tests.rs"]
mod tests;
