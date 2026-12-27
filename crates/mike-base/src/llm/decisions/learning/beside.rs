use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Deserialize;
use serde_json::{Value, json};

use super::answer::as_answer;
use super::case::{Case, Cases};
use super::evidence_store::Today;
use super::hydrate::{about_its_question, texts_of};
use super::model::Told;
use super::policy::Policy;
use super::reading::{Effective, THIS_QUESTION};
use super::run_store::Asked;
use crate::llm::decisions::{Answer, Question};
use crate::store::persistence::{PersistError, PersistHandle};

const MOST_CALLS: usize = 4_000;
const MOST_BUILT_AGAIN: usize = 800;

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
    has_only_a_digest: bool,
}

struct Calls {
    by_case: HashMap<i64, Beside>,
    built_again: usize,
}

impl Beside {
    pub fn read(answers: Value, ask: Value, axis: &str) -> Option<Self> {
        let ask = about_its_question(ask, axis)?;
        let question_key = ask.get(THIS_QUESTION)?.as_str()?.to_owned();
        let mut questions =
            BTreeMap::<String, Question>::deserialize(ask.get("questions")?).ok()?;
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
    let Some(split) = super::split::for_study(cases, policy) else {
        return Vec::new();
    };
    let newest_first = split.test.iter().rev();
    newest_first
        .chain(split.calibration.iter().rev())
        .chain(split.reserved.iter().rev())
        .filter(|case| case.incumbent.is_some())
        .map(|case| case.id)
        .collect()
}

async fn calls(
    persist: &PersistHandle,
    (asked, today): (&Asked, &Today),
    newest_first: &[i64],
) -> Result<Calls, PersistError> {
    let rows = stored(persist, asked, today, newest_first).await?;
    let with_a_digest: BTreeSet<i64> = rows
        .iter()
        .filter(|row| row.has_only_a_digest)
        .map(|row| row.id)
        .collect();
    let to_build: Vec<i64> = newest_first
        .iter()
        .copied()
        .filter(|id| with_a_digest.contains(id))
        .take(MOST_BUILT_AGAIN)
        .collect();
    let mut texts = texts_of(persist, &to_build, false).await?;
    let built_again = texts.len();
    let by_case = rows
        .into_iter()
        .filter_map(|row| {
            let ask = row.ask.or_else(|| texts.remove(&row.id))?;
            Some((row.id, Beside::read(row.answers?, ask, &asked.axis)?))
        })
        .collect();
    Ok(Calls {
        by_case,
        built_again,
    })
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
    let answered = compared(cases, policy);
    let read = answered.get(..MOST_CALLS).unwrap_or(&answered);
    let calls = calls(persist, (asked, today), read).await?;
    let with_a_call = calls.by_case.len();
    let known = put_in_their_calls(&mut cases.usable, calls.by_case, effective);
    Ok(json!({
        "answered_before": answered.len(),
        "read_as_the_caller_does": known,
        "texts_built_again": calls.built_again,
        "left_out_of_the_comparison": {
            "their_call_is_missing": read.len() - with_a_call,
            "their_call_gives_another_answer": with_a_call - known,
            "past_the_most_that_are_read": answered.len() - read.len(),
        },
    }))
}
