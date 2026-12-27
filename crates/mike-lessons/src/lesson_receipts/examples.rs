use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::types::Json;

use super::next_message::{NextSaid, ONLY_APPROVES, ORDERED_AGAIN, next_said};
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

const EXAMPLES: &str = concat!(
    include_str!("examples_named.sql"),
    include_str!("../../../mike-base/src/llm/decisions/learning/sql/origins_now.sql"),
    include_str!("examples.sql"),
);
const LOOKBACK_DAYS: i64 = 45;
const SOURCE_VERSION: i32 = 1;
const COMPOSER_VERSION: u32 = 1;
const APPLIED: &str = "lesson_applied";
const MOMENT_CAME: &str = "lesson_moment_came";
const ACTION: &str = "lesson_action";
const FOLLOWED: &str = "lesson_followed";
const SOURCES: [&str; 6] = [
    APPLIED,
    MOMENT_CAME,
    ACTION,
    FOLLOWED,
    ORDERED_AGAIN,
    ONLY_APPROVES,
];
const JUDGES_REACTION: &str = "turn_reaction_recorded_by_the_turn_judge";

#[derive(Debug, Clone, sqlx::FromRow)]
pub(super) struct Shown {
    pub item_id: i64,
    pub session_id: i64,
    pub group_key: String,
    pub source_key: String,
    pub available_at: DateTime<Utc>,
    pub applied: Option<bool>,
    pub moment_came: Option<bool>,
    pub acted: Option<bool>,
    pub followed: Option<bool>,
    pub names: Json<Vec<String>>,
    pub held_out: bool,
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
    let next = next_said(persist, since).await?;
    let answered: Vec<i64> = next.keys().copied().collect();
    let rows: Vec<Shown> = crate::metrics::time_db("supply_verdict_examples", async move {
        sqlx::query_as(EXAMPLES)
            .bind(since)
            .bind(answered)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    let examples: Vec<NewExample> = rows
        .iter()
        .flat_map(|shown| examples(shown, &next))
        .collect();
    let mut total = Synced::default();
    for source in SOURCES {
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

impl Shown {
    fn says_what_it_names(&self) -> bool {
        let said = ["final_reply", "machine_turns_after"]
            .into_iter()
            .filter_map(|part| self.state.as_ref()?.get(part))
            .map(|part| part.to_string().to_lowercase())
            .collect::<String>();
        let mut names = self.names.0.iter();
        names.any(|name| said.contains(&name.to_lowercase()))
    }

    fn met_the_situation(&self) -> (&'static str, Option<bool>) {
        match self.moment_came {
            Some(came) => (MOMENT_CAME, Some(came)),
            None => (APPLIED, self.applied),
        }
    }

    fn acted_on_it(&self) -> (&'static str, Option<bool>) {
        let followed = self
            .followed
            .filter(|_| !self.held_out)
            .filter(|followed| *followed || !self.says_what_it_names());
        match followed {
            Some(followed) => (FOLLOWED, Some(followed)),
            None => (ACTION, self.acted),
        }
    }
}

struct Settled<'a> {
    axis: &'static str,
    source: &'static str,
    answer: bool,
    writer: &'static str,
    source_key: &'a str,
    available_at: DateTime<Utc>,
}

pub(super) fn examples(shown: &Shown, next: &HashMap<i64, NextSaid>) -> Vec<NewExample> {
    let (met_by, met) = shown.met_the_situation();
    let (acted_by, acted) = shown.acted_on_it();
    let by_receipt = [(SITUATION, met_by, met), (ACTED, acted_by, acted)]
        .into_iter()
        .filter_map(|(axis, source, answer)| {
            Some(Settled {
                axis,
                source,
                answer: answer?,
                writer: "session",
                source_key: &shown.source_key,
                available_at: shown.available_at,
            })
        });
    let by_the_operator = next
        .get(&shown.item_id)
        .filter(|_| !shown.program)
        .map(|said| Settled {
            axis: CORRECTS,
            source: said.source,
            answer: said.corrects,
            writer: "operator",
            source_key: &said.source_key,
            available_at: said.available_at,
        });
    by_receipt
        .chain(by_the_operator)
        .filter_map(|settled| example(shown, &settled))
        .collect()
}

fn example(shown: &Shown, settled: &Settled<'_>) -> Option<NewExample> {
    let axis = settled.axis;
    let asker = audience(shown)?;
    let facts = facts(shown.state.as_ref())?;
    let kept = shown
        .numbers
        .as_ref()
        .and_then(|numbers| numbers.get(axis))
        .cloned();
    let features = kept.or_else(|| numbers::by_question(&facts).get(axis).cloned())?;
    let asked = json!({"state": facts, "questions": jev::questions(asker), THIS_QUESTION: axis});
    Some(NewExample {
        point: POINT.to_owned(),
        variant: jev::question_set(asker).to_owned(),
        axis: axis.to_owned(),
        item_key: format!("supplied_item:{}", shown.item_id),
        group_key: shown.group_key.clone(),
        session_id: Some(shown.session_id),
        decided_at: shown.decided_at,
        available_at: settled.available_at,
        features,
        target: settled.answer.to_string(),
        incumbent: answered(shown, axis),
        ask: Some(made_from(asked, shown.origins.0.clone())),
        writer: settled.writer.to_owned(),
        source: settled.source.to_owned(),
        source_version: SOURCE_VERSION,
        source_key: settled.source_key.to_owned(),
    })
}

#[cfg(test)]
#[path = "examples_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "examples_db_tests.rs"]
mod db_tests;
