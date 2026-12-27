use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::filings::Filed;
use super::reviews::{FILED_LATER, SESSION, VERSION};
use super::sync::rows;
use super::text::{content_words, instructions_missing_from};
use crate::lesson_proposer::placement_pick::{COVERED_KEY, NO_DOCUMENT};
use crate::lesson_proposer::relate_pick;
use crate::llm::decisions::learning::example::options_in;
use crate::llm::decisions::learning::{NewExample, made_from, origin_there};
use crate::store::persistence::{PersistError, PersistHandle};

const MIN_WORDS: usize = 8;
const SAID_AGAIN_IN_TENTHS: usize = 7;
const MOST_TIMES_AS_LONG: usize = 4;
const SKILLS_FOLDER: &str = ".claude/skills/";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct AskedPlacement {
    pub variant: String,
    pub axis: String,
    pub item_key: String,
    pub project_id: i64,
    pub group_key: String,
    pub session_id: Option<i64>,
    pub decided_at: DateTime<Utc>,
    pub incumbent: Option<String>,
    pub features: Value,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Place {
    pub n: i64,
    pub project_id: i64,
    pub within: String,
    pub told: bool,
}

pub struct Statements<'a> {
    filed: Vec<(&'a Filed, BTreeSet<String>)>,
    with_word: BTreeMap<String, Vec<usize>>,
}

impl<'a> Statements<'a> {
    pub fn of(filed: &'a [Filed]) -> Self {
        let filed: Vec<(&Filed, BTreeSet<String>)> = filed
            .iter()
            .map(|filed| (filed, content_words(&filed.text)))
            .collect();
        let mut with_word: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (at, (_, words)) in filed.iter().enumerate() {
            for word in words {
                with_word.entry(word.clone()).or_default().push(at);
            }
        }
        Self { filed, with_word }
    }

    fn sharing_a_rare_word(&self, words: &BTreeSet<String>, needed: usize) -> BTreeSet<usize> {
        let mut found_in: Vec<&[usize]> = words
            .iter()
            .map(|word| self.with_word.get(word).map_or(&[][..], Vec::as_slice))
            .collect();
        found_in.sort_by_key(|at| at.len());
        let enough = words.len() - needed + 1;
        found_in
            .into_iter()
            .take(enough)
            .flatten()
            .copied()
            .collect()
    }

    pub fn that_say(&self, asked: &AskedPlacement) -> Vec<&'a Filed> {
        let words = content_words(&asked.text);
        if words.len() < MIN_WORDS {
            return Vec::new();
        }
        let needed = (words.len() * SAID_AGAIN_IN_TENTHS).div_ceil(10);
        self.sharing_a_rare_word(&words, needed)
            .into_iter()
            .filter_map(|at| self.filed.get(at))
            .filter(|(filed, said)| {
                filed.at > asked.decided_at
                    && said.len() <= MOST_TIMES_AS_LONG * words.len()
                    && said.intersection(&words).count() >= needed
                    && instructions_missing_from(&asked.text, &filed.text).is_empty()
            })
            .map(|(filed, _)| *filed)
            .collect()
    }
}

fn the_shown_one(features: &Value, within: &str) -> Option<String> {
    let named = features.as_object()?;
    let path = within.strip_prefix(SKILLS_FOLDER).unwrap_or(within);
    let is_shown = path != NO_DOCUMENT && options_in(named.keys()).contains(path);
    is_shown.then(|| path.to_owned())
}

pub fn of_asked(asked: &AskedPlacement, said: &[(&Filed, &Place)]) -> Option<NewExample> {
    let filed: Vec<&(&Filed, &Place)> = said
        .iter()
        .filter(|(_, place)| place.project_id == asked.project_id && !place.told)
        .collect();
    let (first, _) = filed.iter().min_by_key(|(f, _)| (f.at, f.edit))?;
    let targets: BTreeSet<String> = filed
        .iter()
        .map(|(filed, place)| match asked.axis.as_str() {
            COVERED_KEY => the_shown_one(&asked.features, &place.within),
            _ => Some(filed.home.to_owned()),
        })
        .collect::<Option<_>>()?;
    let target = targets.first().filter(|_| targets.len() == 1)?.clone();
    Some(NewExample {
        point: relate_pick::POINT.to_owned(),
        variant: asked.variant.clone(),
        axis: asked.axis.clone(),
        item_key: asked.item_key.clone(),
        group_key: asked.group_key.clone(),
        session_id: asked.session_id,
        decided_at: asked.decided_at,
        available_at: first.at,
        features: asked.features.clone(),
        target,
        incumbent: asked.incumbent.clone(),
        ask: Some(made_from(
            json!({}),
            filed
                .iter()
                .map(|(filed, _)| origin_there("tool_use", filed.edit)),
        )),
        writer: SESSION.to_owned(),
        source: FILED_LATER.to_owned(),
        source_version: VERSION,
        source_key: format!("tool_use:{}", first.edit),
    })
}

async fn places(
    persist: &PersistHandle,
    said: &[(usize, &AskedPlacement, &Filed)],
) -> Result<Vec<Place>, PersistError> {
    let sessions: Vec<i64> = said.iter().map(|(_, _, f)| f.session_id).collect();
    let texts: Vec<&str> = said.iter().map(|(_, a, _)| a.text.as_str()).collect();
    let at: Vec<DateTime<Utc>> = said.iter().map(|(_, _, f)| f.at).collect();
    let files: Vec<&str> = said.iter().map(|(_, _, f)| f.file.as_str()).collect();
    crate::metrics::time_db("places_of_later_filings", async move {
        Ok(sqlx::query_as(include_str!("sql/filing_places.sql"))
            .bind(sessions)
            .bind(texts)
            .bind(at)
            .bind(files)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub async fn examples(
    persist: &PersistHandle,
    filed: &[Filed],
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let asked: Vec<AskedPlacement> =
        rows(persist, include_str!("sql/asked_placements.sql"), since).await?;
    let statements = Statements::of(filed);
    let mut said: Vec<(usize, &AskedPlacement, &Filed)> = Vec::new();
    for (question, asked) in asked.iter().enumerate() {
        let again = statements.that_say(asked).into_iter();
        said.extend(again.map(|filed| (question, asked, filed)));
    }
    if said.is_empty() {
        return Ok(Vec::new());
    }
    let places = places(persist, &said).await?;
    let mut placed: BTreeMap<usize, Vec<(&Filed, &Place)>> = BTreeMap::new();
    for place in &places {
        let row = usize::try_from(place.n - 1).unwrap_or(usize::MAX);
        if let Some((question, _, filed)) = said.get(row) {
            placed.entry(*question).or_default().push((*filed, place));
        }
    }
    Ok(placed
        .iter()
        .filter_map(|(question, said)| of_asked(asked.get(*question)?, said))
        .collect())
}

#[cfg(test)]
#[path = "filed_later_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "filed_later_db_tests.rs"]
mod db_tests;
