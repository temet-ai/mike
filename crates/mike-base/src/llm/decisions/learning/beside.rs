use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use serde_json::{Value, json};

use super::answer::as_answer;
use super::case::{Case, Cases};
use super::evidence_store::Today;
use super::model::Told;
use super::policy::Policy;
use super::reading::{Effective, THIS_QUESTION};
use super::run_store::Asked;
use super::split::split;
use crate::llm::decisions::{Answer, Question};
use crate::store::persistence::{PersistError, PersistHandle};

const MOST_CALLS: usize = 4_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Beside {
    question_key: String,
    question: Question,
    answers: BTreeMap<String, Answer>,
    ask: Value,
}

#[derive(sqlx::FromRow)]
struct Stored {
    id: i64,
    answers: Option<Value>,
    ask: Option<Value>,
}

impl Beside {
    pub fn read(answers: Value, ask: Value) -> Option<Self> {
        let questions = ask.get("questions")?;
        let mut questions = BTreeMap::<String, Question>::deserialize(questions).ok()?;
        let question_key = match ask.get(THIS_QUESTION).and_then(Value::as_str) {
            Some(key) => key.to_owned(),
            None if questions.len() == 1 => questions.keys().next()?.clone(),
            None => return None,
        };
        Some(Self {
            question: questions.remove(&question_key)?,
            answers: serde_json::from_value(answers).ok()?,
            question_key,
            ask,
        })
    }

    pub fn as_it_was(&self, effective: Effective) -> Option<String> {
        effective(&self.answers, &self.ask)
    }

    pub fn with_the_fit(&self, told: &Told, effective: Effective) -> Option<String> {
        let mut answers = self.answers.clone();
        answers.insert(self.question_key.clone(), as_answer(&self.question, told));
        effective(&answers, &self.ask)
    }
}

async fn stored(
    persist: &PersistHandle,
    asked: &Asked,
    today: &Today,
    ids: &[i64],
) -> Result<Vec<Stored>, PersistError> {
    crate::metrics::time_db("learning_calls_beside", async {
        Ok(sqlx::query_as(include_str!("sql/calls_beside.sql"))
            .bind(&asked.point)
            .bind(&asked.variant)
            .bind(&asked.axis)
            .bind(ids)
            .bind(&today.as_replayed)
            .bind(&today.model)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

fn compared(cases: &Cases, policy: &Policy) -> Vec<i64> {
    let Some(split) = split(&cases.usable, policy) else {
        return Vec::new();
    };
    let newest_first = split.test.iter().rev();
    newest_first
        .chain(split.calibration.iter().rev())
        .chain(split.reserved.iter().rev())
        .filter(|case| case.incumbent.is_some())
        .map(|case| case.id)
        .take(MOST_CALLS)
        .collect()
}

pub fn put_in_their_calls(
    cases: &mut [Case],
    mut calls: HashMap<i64, Beside>,
    effective: Effective,
) -> usize {
    let mut known = 0;
    for case in cases {
        let call = calls.remove(&case.id);
        let is_whole =
            |call: &Beside| case.incumbent.is_some() && call.as_it_was(effective) == case.incumbent;
        case.beside = call.filter(is_whole);
        known += usize::from(case.beside.is_some());
    }
    known
}

pub async fn read_as_the_caller_does(
    persist: &PersistHandle,
    (asked, today): (&Asked, &Today),
    cases: &mut Cases,
    policy: &Policy,
    effective: Effective,
) -> Result<Value, PersistError> {
    let ids = compared(cases, policy);
    let calls = stored(persist, asked, today, &ids)
        .await?
        .into_iter()
        .filter_map(|row| Some((row.id, Beside::read(row.answers?, row.ask?)?)))
        .collect();
    let known = put_in_their_calls(&mut cases.usable, calls, effective);
    Ok(json!({
        "answered_before": ids.len(),
        "read_as_the_caller_does": known,
        "counted_as_unchanged": ids.len() - known,
    }))
}
