use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::evidence::{Evidence, Supply};
use super::examples::{Example, examples};
use super::sync::{APPLICABLE, VARIANT, rows_of};
use crate::lesson_delivery::prompt_context::PromptContext;
use crate::llm::decisions::learning::reading::THIS_QUESTION;
use crate::llm::decisions::learning::{NewExample, training_set};
use crate::reminders::supply_floor::Candidate;
use crate::reminders::supply_floor::questions::{key, questions, situation_key};
use crate::reminders::supply_floor::state::state;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct Shown {
    pub item_id: i64,
    pub moment_came: Option<bool>,
    pub names_seen: Option<bool>,
    pub came_up_by_itself: bool,
    pub worked: bool,
}

impl Shown {
    fn settles(&self, situational: bool, applied: bool) -> bool {
        let came = self.moment_came == Some(true);
        match (situational, applied) {
            (true, came_up) => came == came_up,
            (false, true) => came || self.came_up_by_itself,
            (false, false) => {
                self.worked && self.moment_came == Some(false) && self.names_seen == Some(false)
            }
        }
    }
}

fn is_known(facts: &Value) -> bool {
    let known = |name: &str| {
        let said = facts.get(name).and_then(Value::as_str);
        said.is_some_and(|said| !said.trim().is_empty())
    };
    ["task", "earlier_ask", "last_assistant_action"]
        .into_iter()
        .any(known)
}

fn asked(supply: &Supply, situational: bool) -> Value {
    let earlier = PromptContext::from_turn(
        supply.earlier_ask.as_deref().unwrap_or_default(),
        supply.earlier_answer.as_deref().unwrap_or_default(),
    );
    let request = supply.asked_request.as_deref().or(supply.prompt.as_deref());
    let lessons = [Candidate {
        id: supply.lesson_id,
        kind: &supply.kind,
        text: &supply.lesson,
        situational,
        topic_line: false,
    }];
    let question = if situational {
        situation_key(supply.lesson_id)
    } else {
        key(supply.lesson_id)
    };
    let facts = state(request.unwrap_or_default(), &earlier, &lessons);
    if !is_known(&facts) {
        return json!({});
    }
    json!({
        "state": facts,
        "questions": questions(&lessons),
        THIS_QUESTION: question,
    })
}

fn no_question() -> Value {
    json!({ "state": {}, "questions": {} })
}

fn todays_question(example: &Example, supply: &Supply, shown: &Shown) -> Value {
    let situational = example.inputs.situational;
    let applied = example.said.applied;
    if applied.is_some_and(|applied| shown.settles(situational, applied)) {
        asked(supply, situational)
    } else {
        no_question()
    }
}

fn with(ask: Option<Value>, question: &Value) -> Option<Value> {
    let mut ask = ask?;
    for (name, value) in question.as_object()? {
        ask[name] = value.clone();
    }
    Some(ask)
}

fn as_asked_today(
    evidence: &Evidence,
    shown: &HashMap<i64, Shown>,
    known_at: DateTime<Utc>,
) -> Vec<NewExample> {
    let supplies: HashMap<i64, &Supply> = evidence
        .supplies
        .iter()
        .map(|supply| (supply.item_id, supply))
        .collect();
    let rows = |example: &Example| {
        let supply = supplies.get(&example.item_id)?;
        let question = todays_question(example, supply, shown.get(&example.item_id)?);
        let mut rows = rows_of(example);
        for row in &mut rows {
            let is_asked = row.axis == APPLICABLE;
            let asked = if is_asked {
                question.clone()
            } else {
                no_question()
            };
            row.ask = with(row.ask.take(), &asked);
        }
        Some(rows)
    };
    examples(evidence, known_at)
        .iter()
        .filter_map(rows)
        .flatten()
        .collect()
}

async fn shown_by_receipts(
    persist: &PersistHandle,
    evidence: &Evidence,
) -> Result<HashMap<i64, Shown>, PersistError> {
    let items = evidence.supplies.iter().map(|supply| supply.item_id);
    let (supplied, stayed_back): (Vec<i64>, Vec<i64>) = items.partition(|item| *item > 0);
    let stayed_back: Vec<i64> = stayed_back.into_iter().map(|item| -item).collect();
    let shown: Vec<Shown> = crate::metrics::time_db("lesson_cases_shown", async {
        sqlx::query_as(include_str!("shown.sql"))
            .bind(supplied)
            .bind(stayed_back)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    Ok(shown.into_iter().map(|one| (one.item_id, one)).collect())
}

pub async fn read_again(
    persist: &PersistHandle,
    wanted: &[training_set::Example],
) -> Result<Vec<NewExample>, PersistError> {
    if !wanted.iter().any(|one| one.variant == VARIANT) {
        return Ok(Vec::new());
    }
    let Some(embedder) = persist.knowledge().current_semantic_embedder().await? else {
        return Ok(Vec::new());
    };
    let lessons = persist.lessons();
    let known_at = lessons
        .newest_lesson_receipt_at()
        .await?
        .unwrap_or_else(Utc::now);
    let evidence = lessons
        .selection_evidence(known_at, (&embedder.embedder_key, &embedder.model))
        .await?;
    let shown = shown_by_receipts(persist, &evidence).await?;
    Ok(as_asked_today(&evidence, &shown, known_at))
}

#[cfg(test)]
#[path = "today_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "today_db_tests.rs"]
mod db_tests;
