use std::sync::{LazyLock, Mutex, PoisonError};

use chrono::{DateTime, Duration, Utc};
use regex::Regex;
use serde_json::{Value, json};

use super::things::{name_other_things, things_named};
use super::{CONSUMER, POINT, QUESTION_SET, item_key, question_key, questions, state_of_texts};
use crate::llm::decisions::learning::{NewExample, Synced, axis_of, made_from, upsert_examples};
use crate::llm::decisions::likeness::{Numbers, Words, flag};
use crate::llm::decisions::trace::{Delivery, Observation, Seen, confirm, observe};
use crate::store::persistence::{PersistError, PersistHandle};

const RESTATED_SQL: &str = include_str!("restated.sql");
const SHOWN_ANSWERS_SQL: &str = "SELECT p.turn_a_id, p.turn_b_id, min(r.weeks), min(r.computed_at)
  FROM eval.repeat_pair_answers p
  JOIN eval.repeat_results r ON r.computed_at >= p.answered_at
 WHERE p.answered_at >= $1 AND p.same IS NOT NULL
 GROUP BY p.turn_a_id, p.turn_b_id";
const WRITER: &str = "operator";
const SOURCE_VERSION: i32 = 1;
const HISTORY_DAYS: i64 = 120;
const CONFIRMED_DAYS: i64 = 3;
const LOOK_BACK_AGAIN_DAYS: i64 = 2;
const ADDS: &str = r"^\s*((oh|ok|okay|and|yes|no|so)[ ,.]+)*(also\M|one more thing|another thing|separately\M|on another note|unrelated\M|different topic|new topic|something else)";
const AGAINST: [&str; 9] = [
    "not", "don", "dont", "never", "stop", "no", "without", "undo", "instead",
];

static SWEPT_AT: Mutex<Option<DateTime<Utc>>> = Mutex::new(None);
static ADDING_WORDS: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(&format!("(?i){}", ADDS.replace(r"\M", r"\b"))).ok());

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct TwoAsks {
    pub session_id: i64,
    pub family: String,
    pub turn_a: i64,
    pub turn_b: i64,
    pub text_a: String,
    pub text_b: String,
    pub at_a: DateTime<Utc>,
    pub at_b: DateTime<Utc>,
    pub adds: bool,
    pub alike: f64,
    pub distance: f64,
    pub origins: sqlx::types::Json<Vec<Value>>,
}

fn is_against(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric())
        .any(|word| AGAINST.contains(&word.to_lowercase().as_str()))
}

pub fn numbers(a: &str, b: &str, cosine: f64) -> Value {
    let (words_a, words_b) = (Words::of(a), Words::of(b));
    let (in_b, in_a) = (words_a.share_in(&words_b), words_b.share_in(&words_a));
    let length = |words: &Words| (words.len() as f64).ln_1p();
    let (things_a, things_b) = (things_named(a), things_named(b));
    let mut numbers = Numbers::default();
    for (name, value) in [
        ("cosine", cosine),
        ("overlap", words_a.overlap(&words_b)),
        ("most_shared", in_a.max(in_b)),
        ("least_shared", in_a.min(in_b)),
        ("longer", (length(&words_a) - length(&words_b)).abs()),
        ("shortest", length(&words_a).min(length(&words_b))),
        ("turned_round", flag(is_against(a) != is_against(b))),
        ("same_thing_named", flag(!things_a.is_disjoint(&things_b))),
    ] {
        numbers.set(name, value);
    }
    numbers.into_value()
}

fn without_adding_words(text: &str) -> String {
    ADDING_WORDS
        .as_ref()
        .map_or_else(
            || text.to_owned(),
            |adds| adds.replace(text, "").into_owned(),
        )
        .trim()
        .to_owned()
}

fn verdict(adds: bool) -> (&'static str, bool) {
    if adds {
        ("ask_added", false)
    } else {
        ("ask_sent_again", true)
    }
}

fn observation(asks: &TwoAsks, adds: bool) -> Observation {
    let (source, same) = verdict(adds);
    Observation {
        point: POINT.to_owned(),
        axis: axis_of(&question_key(0)),
        item_key: item_key(asks.turn_a, asks.turn_b),
        state: Seen::Settled,
        value: Some(same.to_string()),
        writer: WRITER,
        source,
        source_version: SOURCE_VERSION,
        source_key: source_key(asks),
        assisted: false,
        partial: true,
        observed_at: asks.at_b,
        available_at: asks.at_b,
        detail: json!({}),
        withdrawn: adds != asks.adds,
    }
}

fn source_key(asks: &TwoAsks) -> String {
    format!("turn:{}", asks.turn_b)
}

pub fn observations(asks: &TwoAsks) -> [Observation; 2] {
    [observation(asks, asks.adds), observation(asks, !asks.adds)]
}

pub fn example(asks: &TwoAsks) -> NewExample {
    let second = without_adding_words(&asks.text_b);
    let key = question_key(0);
    let (source, target) = verdict(asks.adds);
    NewExample {
        point: POINT.to_owned(),
        variant: QUESTION_SET.to_owned(),
        axis: axis_of(&key),
        item_key: item_key(asks.turn_a, asks.turn_b),
        group_key: asks.family.clone(),
        session_id: Some(asks.session_id),
        decided_at: asks.at_b,
        available_at: asks.at_b,
        features: numbers(&asks.text_a, &second, 1.0 - asks.distance),
        target: target.to_string(),
        incumbent: None,
        ask: Some(made_from(
            json!({
                "state": state_of_texts(&[(&asks.text_a, &second)]),
                "questions": questions(1),
            }),
            asks.origins.0.iter().cloned(),
        )),
        writer: WRITER.to_owned(),
        source: source.to_owned(),
        source_version: SOURCE_VERSION,
        source_key: source_key(asks),
    }
}

async fn confirm_shown_answers(
    persist: &PersistHandle,
    now: DateTime<Utc>,
) -> Result<u64, PersistError> {
    let since = now - Duration::days(CONFIRMED_DAYS);
    let shown = crate::metrics::time_db("repeat_answers_shown", async move {
        sqlx::query_as::<_, (i64, i64, i64, DateTime<Utc>)>(SHOWN_ANSWERS_SQL)
            .bind(since)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    let deliveries: Vec<Delivery> = shown
        .into_iter()
        .map(|(a, b, weeks, at)| {
            let receipt = format!("repeat_result:{weeks}");
            Delivery::arrived(CONSUMER, item_key(a, b), receipt, at)
        })
        .collect();
    confirm(persist, &deliveries).await
}

async fn restated_since(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<TwoAsks>, PersistError> {
    Ok(crate::metrics::time_db("asks_restated", async move {
        sqlx::query_as::<_, TwoAsks>(RESTATED_SQL)
            .bind(since)
            .bind(ADDS)
            .fetch_all(persist.pool())
            .await
    })
    .await?)
}

pub async fn sync_repeats_group_examples(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let now = Utc::now();
    let swept = *SWEPT_AT.lock().unwrap_or_else(PoisonError::into_inner);
    let since = swept.map_or(now - Duration::days(HISTORY_DAYS), |at| {
        at - Duration::days(LOOK_BACK_AGAIN_DAYS)
    });
    confirm_shown_answers(persist, now).await?;
    let mut asks = restated_since(persist, since).await?;
    asks.retain(|asks| !name_other_things(&asks.text_a, &asks.text_b));
    let observed: Vec<Observation> = asks.iter().flat_map(observations).collect();
    observe(persist, &observed).await?;
    let examples: Vec<NewExample> = asks.iter().map(example).collect();
    let synced = upsert_examples(persist, &examples).await?;
    *SWEPT_AT.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
    Ok(synced)
}

#[cfg(test)]
#[path = "examples_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "examples_db_tests.rs"]
mod db_tests;
