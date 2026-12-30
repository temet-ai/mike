use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use crate::llm::decisions::learning::gather::earliest;
use crate::llm::decisions::learning::reading::THIS_QUESTION;
use crate::llm::decisions::learning::training_set::Example;
use crate::llm::decisions::learning::{
    NewExample, SyncScope, Synced, axis_of, made_from, origin_there,
};
use crate::llm::decisions::store;
use crate::reminders::supply_floor::step::QUESTION_SET as AT_A_STEP;
use crate::reminders::supply_floor::{POINT, QUESTION_SET as AT_A_PROMPT};
use crate::store::persistence::{PersistError, PersistHandle};

const SOURCE_VERSION: i32 = 1;
const LOOKBACK_DAYS: i64 = 45;

#[derive(Debug, Clone, Copy)]
pub struct LiveQuestion {
    question_set: &'static str,
    given_at: &'static str,
    sent_by: &'static str,
    answered: &'static str,
    sent: &'static str,
    kept_back: &'static str,
    broader: Option<&'static str>,
    answer: fn(&GivenAtStep) -> Option<bool>,
}

pub const STEP: LiveQuestion = LiveQuestion {
    question_set: AT_A_STEP,
    given_at: "step",
    sent_by: "step_",
    answered: "step_",
    sent: "lesson_step_moment",
    kept_back: "lesson_step_kept_back",
    broader: Some("lesson_step_receipt"),
    answer: |given| given.moment_came,
};
pub const SITUATION: LiveQuestion = LiveQuestion {
    question_set: AT_A_PROMPT,
    given_at: "prompt",
    sent_by: "lesson_",
    answered: "situation_",
    sent: "lesson_situation_receipt",
    kept_back: "lesson_situation_kept_back",
    broader: None,
    answer: |given| given.moment_came,
};
pub const ABOUT_THE_WORK: LiveQuestion = LiveQuestion {
    question_set: AT_A_PROMPT,
    given_at: "prompt",
    sent_by: "lesson_",
    answered: "lesson_",
    sent: "lesson_about_receipt",
    kept_back: "lesson_about_kept_back",
    broader: None,
    answer: GivenAtStep::was_about_the_work,
};

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct GivenAtStep {
    pub session_id: i64,
    pub family: String,
    pub item_key: String,
    pub question_key: String,
    pub asked_at: DateTime<Utc>,
    pub available_at: DateTime<Utc>,
    pub applied: bool,
    pub moment_came: Option<bool>,
    pub names_seen: Option<bool>,
    pub came_up_by_itself: bool,
    pub worked: bool,
    pub acted: Option<String>,
    pub numbers: Option<Value>,
    pub source_key: String,
    pub lesson: Value,
    pub turn_id: Option<i64>,
    pub state: Value,
    pub questions: Value,
}

impl GivenAtStep {
    fn was_about_the_work(&self) -> Option<bool> {
        let names_seen = self.names_seen?;
        if self.moment_came == Some(true) || self.came_up_by_itself {
            return Some(true);
        }
        (self.moment_came == Some(false) && !names_seen && self.worked).then_some(false)
    }

    fn came_from(&self) -> Value {
        let turn = self.turn_id.map(|turn| origin_there("turn", turn));
        let rows = std::iter::once(self.lesson.clone()).chain(turn);
        let asked = json!({
            "state": self.state,
            "questions": self.questions,
            THIS_QUESTION: self.question_key,
        });
        made_from(asked, rows)
    }
}

pub fn example(
    given: &GivenAtStep,
    (question, was_sent): (&LiveQuestion, bool),
) -> Option<NewExample> {
    let numbers = given.numbers.as_ref()?;
    let is_readable = numbers.as_object().is_some_and(|named| !named.is_empty());
    let (source, answer) = question.settled(given, was_sent)?;
    is_readable.then(|| NewExample {
        point: POINT.to_owned(),
        variant: question.question_set.to_owned(),
        axis: axis_of(&given.question_key),
        item_key: given.item_key.clone(),
        group_key: given.family.clone(),
        session_id: Some(given.session_id),
        decided_at: given.asked_at,
        available_at: given.available_at,
        features: numbers.clone(),
        target: answer.to_string(),
        incumbent: given
            .acted
            .clone()
            .filter(|acted| ["true", "false"].contains(&acted.as_str())),
        ask: Some(given.came_from()),
        writer: "session".to_owned(),
        source: source.to_owned(),
        source_version: SOURCE_VERSION,
        source_key: given.source_key.clone(),
    })
}

impl LiveQuestion {
    fn sources(&self) -> impl Iterator<Item = &'static str> {
        [self.sent, self.kept_back].into_iter().chain(self.broader)
    }

    fn settled(&self, given: &GivenAtStep, was_sent: bool) -> Option<(&'static str, bool)> {
        let source = if was_sent { self.sent } else { self.kept_back };
        let exactly = (self.answer)(given).map(|answer| (source, answer));
        let broadly = self.broader.filter(|_| was_sent);
        exactly.or_else(|| Some((broadly?, given.applied)))
    }

    async fn sent_since(
        &self,
        persist: &PersistHandle,
        since: DateTime<Utc>,
    ) -> Result<Vec<GivenAtStep>, PersistError> {
        crate::metrics::time_db("lessons_given_at_a_step", async move {
            Ok(sqlx::query_as(include_str!("given.sql"))
                .bind(since)
                .bind(POINT)
                .bind(self.question_set)
                .bind(self.given_at)
                .bind(self.sent_by)
                .bind(self.answered)
                .fetch_all(persist.pool())
                .await?)
        })
        .await
    }

    async fn kept_back_since(
        &self,
        persist: &PersistHandle,
        since: DateTime<Utc>,
    ) -> Result<Vec<GivenAtStep>, PersistError> {
        crate::metrics::time_db("lessons_kept_back", async move {
            Ok(sqlx::query_as(include_str!("kept_back.sql"))
                .bind(since)
                .bind(POINT)
                .bind(self.question_set)
                .bind(self.sent_by)
                .bind(self.answered)
                .fetch_all(persist.pool())
                .await?)
        })
        .await
    }

    async fn examples_since(
        &self,
        persist: &PersistHandle,
        since: DateTime<Utc>,
    ) -> Result<Vec<NewExample>, PersistError> {
        let sent = self.sent_since(persist, since).await?;
        let kept_back = self.kept_back_since(persist, since).await?;
        let of = |given: &[GivenAtStep], was_sent| -> Vec<NewExample> {
            given
                .iter()
                .filter_map(|one| example(one, (self, was_sent)))
                .collect()
        };
        Ok([of(&sent, true), of(&kept_back, false)].concat())
    }

    async fn sync(
        &self,
        persist: &PersistHandle,
        since: DateTime<Utc>,
    ) -> Result<Synced, PersistError> {
        let examples = self.examples_since(persist, since).await?;
        let mut total = Synced::default();
        for source in self.sources() {
            let rows: Vec<NewExample> = examples
                .iter()
                .filter(|example| example.source == source)
                .cloned()
                .map(NewExample::without_its_text)
                .collect();
            let scope = SyncScope {
                point: POINT.to_owned(),
                source: source.to_owned(),
                source_version: SOURCE_VERSION,
                since,
            };
            let synced = store(persist).sync_learning_examples(&scope, &rows).await?;
            total = total.and(synced);
        }
        Ok(total)
    }
}

pub async fn read_again(
    persist: &PersistHandle,
    wanted: &[Example],
) -> Result<Vec<NewExample>, PersistError> {
    let mut found = Vec::new();
    for question in [&STEP, &SITUATION, &ABOUT_THE_WORK] {
        let of_question: Vec<Example> = wanted
            .iter()
            .filter(|one| question.sources().any(|source| source == one.source))
            .cloned()
            .collect();
        if let Some(since) = earliest(&of_question, POINT) {
            found.extend(question.examples_since(persist, since).await?);
        }
    }
    Ok(found)
}

pub async fn sync_lesson_step_examples(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let since = Utc::now() - Duration::days(LOOKBACK_DAYS);
    let mut total = Synced::default();
    for question in [&STEP, &SITUATION, &ABOUT_THE_WORK] {
        total = total.and(question.sync(persist, since).await?);
    }
    Ok(total)
}

#[cfg(test)]
#[path = "examples_tests.rs"]
mod tests;
