use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::hydrate::TEXTS_AT_ONCE;
use super::text::ORIGINS;
use super::told::Why;
use super::training_set::Example;
use super::{ExampleKey, NewExample};
use crate::store::persistence::{PersistError, PersistHandle};

pub type Gathering<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<NewExample>, PersistError>> + Send + 'a>>;

#[derive(Clone, Copy)]
pub struct Gatherer {
    pub points: &'static [&'static str],
    pub gather: for<'a> fn(&'a PersistHandle, &'a [Example]) -> Gathering<'a>,
}

const BEGAN_BEFORE_IT_WAS_DECIDED: Duration = Duration::days(1);
const QUESTIONS: &str = "questions";

static GATHERERS: OnceLock<Vec<Gatherer>> = OnceLock::new();

pub fn install_gatherers(gatherers: Vec<Gatherer>) {
    GATHERERS.get_or_init(|| gatherers);
}

pub fn earliest(wanted: &[Example], point: &str) -> Option<DateTime<Utc>> {
    let of_point = wanted.iter().filter(|example| example.point == point);
    let decided = of_point.map(|example| example.decided_at).min();
    decided.map(|at| at - BEGAN_BEFORE_IT_WAS_DECIDED)
}

pub(super) type Again = HashMap<i64, Result<Value, Why>>;

fn matched(wanted: &[Example], found: Vec<NewExample>, again: &mut Again) {
    let mut by_key: BTreeMap<ExampleKey, NewExample> =
        found.into_iter().map(|one| (one.key(), one)).collect();
    for example in wanted {
        let Some(found) = by_key.remove(&example.key()) else {
            continue;
        };
        let said = match found.ask.filter(|ask| ask.get(QUESTIONS).is_some()) {
            Some(ask) if found.target == example.target => Ok(ask),
            Some(_) => Err(Why::ReadsDifferently),
            None => Err(Why::NoText),
        };
        again.insert(example.id, said);
    }
}

fn not_read(points: &[&str], error: &PersistError) {
    tracing::warn!(?points, %error, "learning: texts of older examples could not be built again");
}

async fn standing(persist: &PersistHandle, origins: Vec<Value>) -> Result<Vec<i64>, PersistError> {
    crate::metrics::time_db("learning_texts_that_stand", async {
        Ok(sqlx::query_scalar(include_str!("sql/texts_that_stand.sql"))
            .bind(Value::Array(origins))
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

async fn leave_out_what_is_gone(
    persist: &PersistHandle,
    again: &mut Again,
) -> Result<(), PersistError> {
    let made_from: Vec<Value> = again
        .iter()
        .filter_map(|(id, said)| {
            let ask = said.as_ref().ok()?;
            Some(json!({ "id": id, "origins": ask.get(ORIGINS)? }))
        })
        .collect();
    let mut stand = BTreeSet::new();
    for batch in made_from.chunks(TEXTS_AT_ONCE) {
        stand.extend(standing(persist, batch.to_vec()).await?);
    }
    for (id, said) in again.iter_mut() {
        if said.is_ok() && !stand.contains(id) {
            *said = Err(Why::Gone);
        }
    }
    Ok(())
}

pub(super) async fn read_again(
    persist: &PersistHandle,
    textless: &[Example],
) -> Result<Again, PersistError> {
    let mut again = Again::new();
    for gatherer in GATHERERS.get().into_iter().flatten() {
        let wanted: Vec<Example> = textless
            .iter()
            .filter(|one| gatherer.points.contains(&one.point.as_str()))
            .filter(|one| !matches!(again.get(&one.id), Some(Ok(_))))
            .cloned()
            .collect();
        if wanted.is_empty() {
            continue;
        }
        match (gatherer.gather)(persist, &wanted).await {
            Ok(found) => matched(&wanted, found, &mut again),
            Err(error) => {
                not_read(gatherer.points, &error);
                for one in &wanted {
                    again.entry(one.id).or_insert(Err(Why::Unread));
                }
            }
        }
    }
    leave_out_what_is_gone(persist, &mut again).await?;
    Ok(again)
}

#[cfg(test)]
#[path = "gather_db_tests.rs"]
mod db_tests;
