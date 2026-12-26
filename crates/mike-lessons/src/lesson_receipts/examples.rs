use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::types::Json;

use crate::judge_worker::supply_verdict::jev::{
    self, ACTED, CORRECTS, POINT, PROGRAM_QUESTION_SET, QUESTION_SET, SITUATION,
};
use crate::judge_worker::supply_verdict::numbers;
use crate::judge_worker::supply_verdict::traced::effective;
use crate::llm::decisions::learning::reading::THIS_QUESTION;
use crate::llm::decisions::learning::replay::{Composer, Effective};
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced, made_from};
use crate::llm::decisions::{self, Answer};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::wire::genuine::PromptAuthor;

const LOOKBACK_DAYS: i64 = 45;
const SOURCE_VERSION: i32 = 1;
const COMPOSER_VERSION: u32 = 1;
const APPLIED: &str = "lesson_applied";
const ACTION: &str = "lesson_action";
const JUDGES_REACTION: &str = "turn_reaction_recorded_by_the_turn_judge";

#[derive(Debug, Clone, sqlx::FromRow)]
pub(super) struct Shown {
    pub item_id: i64,
    pub session_id: i64,
    pub group_key: String,
    pub source_key: String,
    pub available_at: DateTime<Utc>,
    pub applied: Option<bool>,
    pub acted: Option<bool>,
    pub program: bool,
    pub origins: Json<Vec<Value>>,
    pub decided_at: DateTime<Utc>,
    pub variant: String,
    pub state: Option<Value>,
    pub numbers: Option<Value>,
    pub answers: Option<Value>,
    pub answered_variant: Option<String>,
}

pub async fn sync_supply_verdict_examples(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let since = Utc::now() - Duration::days(LOOKBACK_DAYS);
    let rows: Vec<Shown> = crate::metrics::time_db("supply_verdict_examples", async move {
        sqlx::query_as(include_str!("examples.sql"))
            .bind(since)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    let examples: Vec<NewExample> = rows.iter().flat_map(examples).collect();
    let mut total = Synced::default();
    for source in [APPLIED, ACTION] {
        let scope = SyncScope {
            point: POINT.to_owned(),
            source: source.to_owned(),
            source_version: SOURCE_VERSION,
            since,
        };
        let of_source: Vec<NewExample> = examples
            .iter()
            .filter(|example| example.source == source)
            .cloned()
            .collect();
        let synced = decisions::store(persist)
            .sync_learning_examples(&scope, &of_source)
            .await?;
        total = total.and(synced);
    }
    Ok(total)
}

fn asker_in(variant: &str) -> PromptAuthor {
    if variant.contains("program") {
        PromptAuthor::Launcher
    } else {
        PromptAuthor::Person
    }
}

fn audience(shown: &Shown) -> Option<PromptAuthor> {
    let asker = if shown.program {
        PromptAuthor::Launcher
    } else {
        PromptAuthor::Person
    };
    (asker_in(&shown.variant) == asker).then_some(asker)
}

fn facts(state: Option<&Value>) -> Option<Value> {
    let mut facts = state?.as_object()?.clone();
    if !facts.contains_key("supplied_turn_tool_calls") {
        return None;
    }
    facts.remove(JUDGES_REACTION);
    facts.remove("_learning");
    Some(Value::Object(facts))
}

fn answered(shown: &Shown, axis: &str) -> Option<String> {
    let current = shown
        .answered_variant
        .as_deref()
        .is_some_and(|variant| [QUESTION_SET, PROGRAM_QUESTION_SET].contains(&variant));
    let answers: BTreeMap<String, Answer> =
        serde_json::from_value(shown.answers.clone().filter(|_| current)?).ok()?;
    effective(axis, &answers).map(|answer| answer.to_string())
}

fn situation_today(answers: &BTreeMap<String, Answer>, _ask: &Value) -> Option<String> {
    effective(SITUATION, answers).map(|answer| answer.to_string())
}

fn acted_today(answers: &BTreeMap<String, Answer>, _ask: &Value) -> Option<String> {
    effective(ACTED, answers).map(|answer| answer.to_string())
}

fn corrected_today(answers: &BTreeMap<String, Answer>, _ask: &Value) -> Option<String> {
    effective(CORRECTS, answers).map(|answer| answer.to_string())
}

pub fn composers() -> Vec<Composer> {
    let of = |axis: &'static str, effective: Effective| Composer {
        point: POINT,
        axis,
        version: COMPOSER_VERSION,
        effective,
    };
    vec![
        of(SITUATION, situation_today),
        of(ACTED, acted_today),
        of(CORRECTS, corrected_today),
    ]
}

pub(super) fn examples(shown: &Shown) -> Vec<NewExample> {
    [
        (SITUATION, APPLIED, shown.applied),
        (ACTED, ACTION, shown.acted),
    ]
    .into_iter()
    .filter_map(|(axis, source, answer)| example(shown, (axis, source), answer?))
    .collect()
}

fn example(
    shown: &Shown,
    (axis, source): (&'static str, &'static str),
    answer: bool,
) -> Option<NewExample> {
    let asker = audience(shown)?;
    let facts = facts(shown.state.as_ref())?;
    let kept = shown
        .numbers
        .as_ref()
        .and_then(|numbers| numbers.get(axis))
        .cloned();
    let features = kept.unwrap_or_else(|| numbers::of(&facts));
    let asked = json!({"state": facts, "questions": jev::questions(asker), THIS_QUESTION: axis});
    Some(NewExample {
        point: POINT.to_owned(),
        variant: jev::question_set(asker).to_owned(),
        axis: axis.to_owned(),
        item_key: format!("supplied_item:{}", shown.item_id),
        group_key: shown.group_key.clone(),
        session_id: Some(shown.session_id),
        decided_at: shown.decided_at,
        available_at: shown.available_at,
        features,
        target: answer.to_string(),
        incumbent: answered(shown, axis),
        ask: Some(made_from(asked, shown.origins.0.clone())),
        writer: "session".to_owned(),
        source: source.to_owned(),
        source_version: SOURCE_VERSION,
        source_key: shown.source_key.clone(),
    })
}

#[cfg(test)]
#[path = "examples_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "examples_db_tests.rs"]
mod db_tests;
