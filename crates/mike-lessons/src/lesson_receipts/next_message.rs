use std::collections::HashMap;

use chrono::{DateTime, Utc};

use super::moment::Vocabulary;
use super::obligation::{Obligation, read};
use crate::llm::decisions::operator_text::typed_by_operator;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const ORDERED_AGAIN: &str = "lesson_ordered_again";
pub const ONLY_APPROVES: &str = "next_message_only_approves";

const MOST_PHRASES: usize = 4;
const APPROVALS: [&str; 34] = [
    "agreed",
    "all good",
    "approved",
    "carry on",
    "continue",
    "correct",
    "do it",
    "excellent",
    "go ahead",
    "go on",
    "good",
    "great",
    "lgtm",
    "looks good",
    "merge it",
    "nice",
    "ok",
    "okay",
    "perfect",
    "please continue",
    "please do",
    "please go ahead",
    "proceed",
    "ship it",
    "sounds good",
    "sure",
    "thank you",
    "thanks",
    "well done",
    "yeah",
    "yep",
    "yes",
    "yes please",
    "yes thanks",
];

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub(super) struct Answered {
    pub item_id: i64,
    pub item_text: String,
    pub prompt: String,
    pub next_turn_id: i64,
    pub next_message: String,
    pub available_at: DateTime<Utc>,
    pub went_against: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NextSaid {
    pub corrects: bool,
    pub source: &'static str,
    pub source_key: String,
    pub available_at: DateTime<Utc>,
}

fn only_approves(message: &str) -> bool {
    let phrases: Vec<String> = message
        .split(['.', ',', '!', ';', '\n'])
        .map(|phrase| phrase.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|phrase| !phrase.is_empty())
        .map(|phrase| phrase.to_lowercase())
        .collect();
    (1..=MOST_PHRASES).contains(&phrases.len())
        && phrases
            .iter()
            .all(|phrase| APPROVALS.contains(&phrase.as_str()))
}

fn orders_the_same(lesson: &Obligation, said: &Obligation) -> bool {
    lesson.polarity == said.polarity && lesson.action == said.action
}

impl Answered {
    fn is_ordered_again(&self, typed: &str, known: &Vocabulary) -> bool {
        if !self.went_against {
            return false;
        }
        let lesson = read(&self.item_text, known).obligations;
        let said = read(typed, known).obligations;
        lesson
            .iter()
            .filter(|one| !self.prompt.contains(&one.action.phrase()))
            .any(|one| said.iter().any(|again| orders_the_same(one, again)))
    }

    pub(super) fn said(&self, known: &Vocabulary) -> Option<NextSaid> {
        let typed = typed_by_operator(&self.next_message)?;
        let (corrects, source) = if only_approves(&typed) {
            (false, ONLY_APPROVES)
        } else if self.is_ordered_again(&typed, known) {
            (true, ORDERED_AGAIN)
        } else {
            return None;
        };
        Some(NextSaid {
            corrects,
            source,
            source_key: format!("turn:{}", self.next_turn_id),
            available_at: self.available_at,
        })
    }
}

pub(super) async fn next_said(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<HashMap<i64, NextSaid>, PersistError> {
    let answered: Vec<Answered> = crate::metrics::time_db("lesson_next_messages", async move {
        sqlx::query_as(include_str!("next_message.sql"))
            .bind(since)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    if answered.is_empty() {
        return Ok(HashMap::new());
    }
    let known = persist.lessons().vocabulary().await?;
    Ok(answered
        .iter()
        .filter_map(|one| Some((one.item_id, one.said(&known)?)))
        .collect())
}

#[cfg(test)]
#[path = "next_message_tests.rs"]
mod tests;
