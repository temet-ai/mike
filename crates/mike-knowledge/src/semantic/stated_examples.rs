use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::types::Json;

use super::pattern_examples::corrected_answers;
use super::pattern_numbers::of_correction;
use super::stated_mistakes::{
    Corrected, RETRACTION_FILTER, STATEMENT_FILTER, Used, mistake, takes_it_back,
};
use super::tag_decide::{
    NONE_KEY, POINT, QUESTION_SET, Unit, item_key, patterns, question_key, questions, state,
};
use super::tagger::AnchorHit;
use crate::llm::decisions::learning::gather::earliest;
use crate::llm::decisions::learning::training_set::Example;
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced, axis_of, made_from};
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::semantic::CorrectionForTagging;
use crate::store::persistence::{PersistError, PersistHandle};

pub const STATED_MISTAKE: &str = "stated_mistake";
pub const RETRACTED: &str = "retracted_correction";
pub const VERSION: i32 = 1;

const STATED_MISTAKES: &str = concat!(
    include_str!("stated_said.sql"),
    include_str!("../../../mike-base/src/llm/decisions/learning/sql/origins_now.sql"),
    include_str!("stated_mistakes.sql"),
);

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct StatedRow {
    pub item_id: i64,
    pub corrected_turn_id: i64,
    pub anchors: Json<Vec<AnchorHit>>,
    pub shown: String,
    pub request_id: Option<i64>,
    pub session_id: Option<i64>,
    pub turn_id: i64,
    pub words: Option<String>,
    pub said_at: DateTime<Utc>,
    pub reply_turn_id: Option<i64>,
    pub reply: Option<String>,
    pub replied_at: Option<DateTime<Utc>>,
    pub decided_at: DateTime<Utc>,
    pub incumbent: Option<String>,
    pub checks: i32,
    pub looked_after_change: Option<bool>,
    pub ended_on: String,
    pub wait_backing: Option<String>,
    pub stopped_by_hand: bool,
    pub tool_calls: i64,
    pub used: Json<Vec<Used>>,
    pub origins: Json<Vec<Value>>,
    pub reply_origin: Option<Value>,
}

struct Label {
    target: String,
    source: &'static str,
    source_key: String,
    known_at: DateTime<Utc>,
    witness: Option<Value>,
}

#[derive(Debug, Default)]
pub struct Texts {
    pub examples: HashMap<i64, String>,
    pub answers: HashMap<i64, String>,
}

impl StatedRow {
    fn corrected(&self) -> Corrected {
        Corrected {
            checks: self.checks,
            looked_after_change: self.looked_after_change,
            ended_on: self.ended_on.clone(),
            wait_backing: self.wait_backing.clone(),
            stopped_by_hand: self.stopped_by_hand,
            tool_calls: self.tool_calls,
            used: self.used.0.clone(),
        }
    }

    fn taken_back(&self) -> Option<Label> {
        let (turn, reply, at) = (
            self.reply_turn_id?,
            self.reply.as_deref()?,
            self.replied_at?,
        );
        let witness = Some(self.reply_origin.clone()?);
        takes_it_back(reply).then(|| Label {
            target: NONE_KEY.to_owned(),
            source: RETRACTED,
            source_key: format!("turn:{turn}/turn:{}", self.turn_id),
            known_at: at,
            witness,
        })
    }

    fn stated(&self) -> Option<Label> {
        let pattern = mistake(self.words.as_deref()?, &self.corrected())?;
        Some(Label {
            target: pattern.to_owned(),
            source: STATED_MISTAKE,
            source_key: format!("turn:{}/turn:{}", self.corrected_turn_id, self.turn_id),
            known_at: self.said_at,
            witness: None,
        })
    }

    fn label(&self) -> Option<Label> {
        self.taken_back().or_else(|| self.stated())
    }
}

fn correction(row: &StatedRow) -> CorrectionForTagging {
    CorrectionForTagging {
        item_id: row.item_id,
        corrected_turn_id: row.corrected_turn_id,
        session_uuid: String::new(),
        request_id: row.request_id,
        qualification: String::new(),
        qualification_ref: String::new(),
        embedding: String::new(),
    }
}

pub fn example(row: &StatedRow, texts: &Texts) -> Option<NewExample> {
    let label = row.label()?;
    let session_id = row.session_id?;
    let correction = correction(row);
    let anchors = row
        .anchors
        .iter()
        .map(|anchor| Some((anchor.clone(), texts.examples.get(&anchor.item_id)?.clone())))
        .collect::<Option<Vec<_>>>()?;
    let unit = Unit {
        correction: &correction,
        text: row.shown.clone(),
        done: texts
            .answers
            .get(&row.corrected_turn_id)
            .cloned()
            .unwrap_or_default(),
        anchors,
    };
    if label.target != NONE_KEY && !patterns(&unit).contains(&label.target) {
        return None;
    }
    let group = [unit];
    let asked = state(&group);
    Some(NewExample {
        point: POINT.to_owned(),
        variant: QUESTION_SET.to_owned(),
        axis: axis_of(&question_key(row.item_id)),
        item_key: item_key(row.item_id),
        group_key: format!("session:{session_id}"),
        session_id: Some(session_id),
        decided_at: row.decided_at,
        available_at: label.known_at.max(row.decided_at),
        features: of_correction(&asked["corrections"][0]),
        target: label.target,
        incumbent: row.incumbent.clone(),
        ask: Some(made_from(
            json!({ "state": asked, "questions": questions(&group) }),
            row.origins.0.iter().cloned().chain(label.witness),
        )),
        writer: "operator".to_owned(),
        source: label.source.to_owned(),
        source_version: VERSION,
        source_key: label.source_key,
    })
}

async fn rows(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<StatedRow>, PersistError> {
    crate::metrics::time_db("stated_mistakes", async move {
        Ok(sqlx::query_as(STATED_MISTAKES)
            .bind(since)
            .bind(STATEMENT_FILTER)
            .bind(RETRACTION_FILTER)
            .bind(QUESTION_SET)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

async fn texts(persist: &PersistHandle, labelled: &[StatedRow]) -> Result<Texts, PersistError> {
    let turns: Vec<i64> = labelled.iter().map(|row| row.corrected_turn_id).collect();
    let mut shown: Vec<i64> = labelled
        .iter()
        .flat_map(|row| row.anchors.iter().map(|anchor| anchor.item_id))
        .collect();
    shown.sort_unstable();
    shown.dedup();
    let examples = persist.knowledge().semantic_item_texts(&shown).await?;
    Ok(Texts {
        examples: examples.into_iter().map(|row| (row.id, row.text)).collect(),
        answers: corrected_answers(persist, &turns).await?,
    })
}

async fn found_since(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let mut labelled = rows(persist, since).await?;
    labelled.retain(|row| row.label().is_some());
    let texts = texts(persist, &labelled).await?;
    Ok(labelled
        .iter()
        .filter_map(|row| example(row, &texts))
        .collect())
}

pub async fn read_again(
    persist: &PersistHandle,
    wanted: &[Example],
) -> Result<Vec<NewExample>, PersistError> {
    match earliest(wanted, POINT) {
        Some(since) => found_since(persist, since).await,
        None => Ok(Vec::new()),
    }
}

pub async fn sync(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Synced, PersistError> {
    let found = found_since(persist, since).await?;
    let mut synced = Synced::default();
    for source in [STATED_MISTAKE, RETRACTED] {
        let of_source: Vec<NewExample> = found
            .iter()
            .filter(|example| example.source == source)
            .cloned()
            .collect();
        let scope = SyncScope {
            point: POINT.to_owned(),
            source: source.to_owned(),
            source_version: VERSION,
            since,
        };
        let written = crate::llm::decisions::store(persist)
            .sync_learning_examples(&scope, &of_source)
            .await?;
        synced = synced.and(written);
    }
    Ok(synced)
}

#[cfg(test)]
#[path = "stated_examples_tests.rs"]
mod tests;
