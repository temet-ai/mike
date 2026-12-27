use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::sweep::{BATCH, BATCHES};
use crate::llm::decisions::text::tail_chars;
use crate::memory_keeper::resolve_text::typed_words;
use crate::reminders::supply_floor::state::both_ends;
use crate::store::persistence::lessons_repo::{LessonsDb, LessonsPersist as _};
use crate::store::persistence::{PersistError, PersistHandle};

const SHORTEST_WITHIN_A_LONGER_TEXT: usize = 40;
const ONLY_THE_LAST_CHARS_ONCE: usize = 1_500;
const TURNS_ARE_IN_AFTER_HOURS: i64 = 1;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
struct AskedRow {
    opportunity_id: Uuid,
    task: String,
    request_id: Option<i64>,
    prompt: Option<String>,
}

#[derive(Debug, Default, PartialEq)]
struct PastDecision {
    task: String,
    later: Vec<(i64, String)>,
}

fn whole_lines(text: &str) -> String {
    text.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_the_prompt(asked: &str, prompt: &str) -> bool {
    let typed = typed_words(prompt);
    let as_asked = [
        both_ends(&typed),
        tail_chars(&typed, ONLY_THE_LAST_CHARS_ONCE).to_owned(),
        prompt.to_owned(),
    ];
    if as_asked.iter().any(|words| whole_lines(words) == asked) {
        return true;
    }
    asked.chars().count() >= SHORTEST_WITHIN_A_LONGER_TEXT
        && format!("\n{}\n", whole_lines(prompt)).contains(&format!("\n{asked}\n"))
}

impl PastDecision {
    fn request(&self) -> Option<i64> {
        let asked = whole_lines(&self.task);
        if asked.is_empty() {
            return None;
        }
        let mut same = self
            .later
            .iter()
            .filter(|(_, prompt)| is_the_prompt(&asked, prompt));
        let (request, _) = same.next()?;
        same.next().is_none().then_some(*request)
    }
}

fn decisions(rows: Vec<AskedRow>) -> BTreeMap<Uuid, PastDecision> {
    let mut found: BTreeMap<Uuid, PastDecision> = BTreeMap::new();
    for row in rows {
        let decision = found.entry(row.opportunity_id).or_default();
        decision.task = row.task;
        decision.later.extend(row.request_id.zip(row.prompt));
    }
    found
}

pub(super) async fn link_past_decisions(
    persist: &PersistHandle,
    now: DateTime<Utc>,
) -> Result<u64, PersistError> {
    let mut linked = 0;
    for _ in 0..BATCHES {
        let asked = decisions(persist.lessons().past_asked(BATCH, now).await?);
        let looked_at = asked.len() as i64;
        let found: Vec<(Uuid, Option<i64>)> = asked
            .iter()
            .map(|(decision, asked)| (*decision, asked.request()))
            .collect();
        linked += found
            .iter()
            .filter(|(_, request)| request.is_some())
            .count() as u64;
        persist.lessons().keep_past_requests(&found, now).await?;
        if looked_at < BATCH {
            break;
        }
    }
    Ok(linked)
}

impl LessonsDb<'_> {
    async fn past_asked(
        self,
        limit: i64,
        now: DateTime<Utc>,
    ) -> Result<Vec<AskedRow>, PersistError> {
        crate::metrics::time_db("past_lesson_decisions", async move {
            Ok(sqlx::query_as(include_str!("past_asked.sql"))
                .bind(limit)
                .bind(now - Duration::hours(TURNS_ARE_IN_AFTER_HOURS))
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }

    async fn keep_past_requests(
        self,
        found: &[(Uuid, Option<i64>)],
        now: DateTime<Utc>,
    ) -> Result<(), PersistError> {
        if found.is_empty() {
            return Ok(());
        }
        let (decisions, requests): (Vec<Uuid>, Vec<Option<i64>>) = found.iter().copied().unzip();
        crate::metrics::time_db("keep_past_lesson_requests", async move {
            sqlx::query(include_str!("past_requests.sql"))
                .bind(decisions)
                .bind(requests)
                .bind(now)
                .execute(self.pool())
                .await?;
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
#[path = "past_requests_tests.rs"]
mod tests;
