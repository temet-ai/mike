use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::types::Json;
use uuid::Uuid;

use super::search_decide::{
    CONSUMER, POINT, QUESTION_SET, destination, is_relevant, question_key, result_key,
};
use crate::llm::decisions::ask_of_record::{RecordKey, ask_of_record};
use crate::llm::decisions::learning::hydrate::{Rebuilder, Rebuilding};
use crate::llm::decisions::learning::text::{DIGEST, digest_of, made_from, origin_there};
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced, axis_of};
use crate::llm::decisions::seen::observe_examples;
use crate::llm::decisions::store;
use crate::llm::decisions::trace::{Delivery, confirm};
use crate::search_events::numbers::{Graded, Placed, exposed, of_result, of_the_order, option_key};
use crate::search_events::used_order::{self, AXIS, item_key, subject_key};
use crate::store::persistence::{PersistError, PersistHandle};

const USED_SQL: &str = include_str!("used_results.sql");
const STORED_GRADES_SQL: &str =
    "SELECT event_id, graded_at FROM memory.search_grades WHERE graded_at >= $1";
const ORDERED_SEARCHES_SQL: &str = "SELECT id, decided_as, created_at FROM memory.search_events
 WHERE decided_as IS NOT NULL AND created_at >= $1";
const HISTORY_DAYS: i64 = 120;
const CONFIRMED_DAYS: i64 = 3;
pub const SOURCE: &str = "search_result_used";
pub const SOURCE_VERSION: i32 = 1;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UsedSearch {
    pub event_id: i64,
    pub session_id: i64,
    pub family: String,
    pub query: String,
    pub returned: Value,
    pub used_references: Vec<String>,
    pub asked_at: DateTime<Utc>,
    pub known_at: DateTime<Utc>,
    pub first_ten: Option<Value>,
    pub turn_prompt: Option<String>,
    pub answers: Option<Value>,
    pub record_id: Option<i64>,
    pub asked_state: Option<Value>,
    pub asked_questions: Option<Value>,
    pub decided_as: Option<Uuid>,
    pub decided_on: Option<Value>,
    pub turn_id: Option<i64>,
    pub named: Json<BTreeMap<String, Option<Value>>>,
}

struct About {
    axis: String,
    item_key: String,
    source_key: String,
    came_from: Value,
}

impl UsedSearch {
    fn placed(&self) -> Vec<Placed> {
        Self::listed(&self.returned)
    }

    fn placed_by_search(&self) -> Option<Vec<Placed>> {
        match self.decided_as {
            Some(_) => Some(Self::listed(&self.decided_on.as_ref()?["results"])),
            None => Some(self.placed()),
        }
    }

    fn listed(results: &Value) -> Vec<Placed> {
        let listed = results.as_array();
        exposed(
            listed
                .into_iter()
                .flatten()
                .filter_map(Placed::of_logged)
                .collect(),
        )
    }

    fn was_used(&self, reference: &str) -> bool {
        self.used_references.iter().any(|used| used == reference)
    }

    fn came_from<'a>(
        &'a self,
        digest: String,
        references: impl IntoIterator<Item = &'a str>,
    ) -> Option<Value> {
        let mut rows = vec![origin_there("session", self.session_id)];
        rows.extend(self.turn_id.map(|turn| origin_there("turn", turn)));
        for named in references.into_iter().filter_map(|one| self.named.get(one)) {
            rows.push(named.clone()?);
        }
        Some(made_from(json!({ DIGEST: digest }), rows))
    }

    fn event(&self) -> String {
        format!("search_event:{}", self.event_id)
    }

    fn as_asked(&self, question: &str) -> Option<(String, String)> {
        let (state, questions) = (self.asked_state.as_ref()?, self.asked_questions.as_ref()?);
        questions.get(question)?;
        let key = RecordKey {
            event: &self.event(),
            record: self.record_id?,
            question,
        };
        Some((digest_of(state, questions), key.written()))
    }

    fn example(&self, about: About, features: Value, answers: Answers) -> NewExample {
        NewExample {
            point: POINT.to_owned(),
            variant: QUESTION_SET.to_owned(),
            axis: about.axis,
            item_key: about.item_key,
            group_key: self.family.clone(),
            session_id: Some(self.session_id),
            decided_at: self.asked_at,
            available_at: self.known_at,
            features,
            target: answers.right,
            incumbent: answers.given,
            ask: Some(about.came_from),
            writer: "session".to_owned(),
            source: SOURCE.to_owned(),
            source_version: SOURCE_VERSION,
            source_key: about.source_key,
        }
    }

    fn of_order(&self) -> Option<NewExample> {
        let placed = self.placed_by_search()?;
        let shown_first = self.placed().into_iter().next()?.reference;
        let given = placed.iter().position(|p| p.reference == shown_first)?;
        let of_search = match self.decided_as {
            Some(search) => subject_key(search),
            None => self.event(),
        };
        let first_used = placed.iter().position(|p| self.was_used(&p.reference))?;
        let facts = json!({
            "query": self.query,
            "results": placed.iter().map(Placed::as_logged).collect::<Vec<_>>(),
        });
        let shown = self.placed();
        let references = shown.iter().map(|p| p.reference.as_str());
        let about = About {
            axis: AXIS.to_owned(),
            item_key: item_key(&of_search),
            source_key: self.event(),
            came_from: self.came_from(digest_of_facts(AXIS, &facts), references)?,
        };
        (placed.len() > 1).then(|| {
            self.example(
                about,
                of_the_order(&self.query, &placed),
                Answers {
                    right: option_key(first_used + 1),
                    given: Some(option_key(given + 1)),
                },
            )
        })
    }

    fn of_results(&self) -> Vec<NewExample> {
        let texts: BTreeMap<String, String> = self
            .placed()
            .into_iter()
            .filter_map(|placed| Some((placed.reference, placed.text?)))
            .collect();
        let graded = self.first_ten.as_ref().and_then(Value::as_array);
        graded
            .into_iter()
            .flatten()
            .filter_map(|result| {
                let reference = result["reference"].as_str()?;
                let position = usize::try_from(result["position"].as_u64()?).ok()?;
                let text = texts.get(reference).filter(|_| self.was_used(reference))?;
                let key = question_key(position);
                let features = of_result(
                    &self.query,
                    self.turn_prompt.as_deref(),
                    Graded {
                        position,
                        text,
                        query_score: result["query_score"].as_f64(),
                        turn_score: result["turn_score"].as_f64(),
                    },
                );
                let given = self
                    .answers
                    .as_ref()
                    .and_then(|answers| answers[&key]["noul"].as_f64())
                    .map(|p| is_relevant(p).to_string());
                let answers = Answers {
                    right: true.to_string(),
                    given,
                };
                let axis = axis_of(&key);
                let facts = json!({
                    "query": self.query, "turn_prompt": self.turn_prompt, "result": text,
                });
                let (digest, source_key) = self
                    .as_asked(&key)
                    .unwrap_or_else(|| (digest_of_facts(&axis, &facts), self.event()));
                let about = About {
                    came_from: self.came_from(digest, [reference])?,
                    source_key,
                    item_key: result_key(self.event_id, reference),
                    axis,
                };
                Some(self.example(about, features, answers))
            })
            .collect()
    }
}

fn digest_of_facts(axis: &str, facts: &Value) -> String {
    digest_of(
        facts,
        &json!({ "question_set": QUESTION_SET, "axis": axis }),
    )
}

async fn asked_then(
    persist: &PersistHandle,
    source_key: &str,
) -> Result<Option<Value>, PersistError> {
    match RecordKey::read(source_key) {
        Some(key) => ask_of_record(persist, POINT, key).await,
        None => Ok(None),
    }
}

fn rebuilt<'a>(persist: &'a PersistHandle, source_key: &'a str) -> Rebuilding<'a> {
    Box::pin(asked_then(persist, source_key))
}

pub fn rebuilders() -> Vec<Rebuilder> {
    vec![Rebuilder {
        source: SOURCE,
        source_version: SOURCE_VERSION,
        rebuild: rebuilt,
    }]
}

struct Answers {
    right: String,
    given: Option<String>,
}

pub fn examples(search: &UsedSearch) -> Vec<NewExample> {
    let mut rows = search.of_results();
    rows.extend(search.of_order());
    rows
}

pub async fn sync_search_grade_examples(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let since = Utc::now() - Duration::days(HISTORY_DAYS);
    let used = crate::metrics::time_db("search_used_results", async move {
        sqlx::query_as::<_, UsedSearch>(USED_SQL)
            .bind(since)
            .bind(QUESTION_SET)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    let found: Vec<NewExample> = used.iter().flat_map(examples).collect();
    let scope = SyncScope {
        point: POINT.to_owned(),
        source: SOURCE.to_owned(),
        source_version: SOURCE_VERSION,
        since,
    };
    confirm_stored_grades(persist).await?;
    confirm_ordered_searches(persist).await?;
    observe_examples(
        persist,
        found.iter().map(|row| (row, serde_json::json!({}))),
    )
    .await?;
    store(persist).sync_learning_examples(&scope, &found).await
}

async fn confirm_stored_grades(persist: &PersistHandle) -> Result<u64, PersistError> {
    let since = Utc::now() - Duration::days(CONFIRMED_DAYS);
    let stored = crate::metrics::time_db("search_grades_stored", async move {
        sqlx::query_as::<_, (i64, DateTime<Utc>)>(STORED_GRADES_SQL)
            .bind(since)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    let deliveries: Vec<Delivery> = stored
        .into_iter()
        .map(|(event_id, at)| {
            let place = destination(event_id);
            Delivery::arrived(CONSUMER, place.clone(), place, at)
        })
        .collect();
    confirm(persist, &deliveries).await
}

async fn confirm_ordered_searches(persist: &PersistHandle) -> Result<u64, PersistError> {
    let since = Utc::now() - Duration::days(CONFIRMED_DAYS);
    let answered = crate::metrics::time_db("searches_ordered", async move {
        sqlx::query_as::<_, (i64, Uuid, DateTime<Utc>)>(ORDERED_SEARCHES_SQL)
            .bind(since)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    let deliveries: Vec<Delivery> = answered
        .into_iter()
        .map(|(event_id, search, at)| {
            let receipt = format!("search_event:{event_id}");
            Delivery::arrived(used_order::CONSUMER, subject_key(search), receipt, at)
        })
        .collect();
    confirm(persist, &deliveries).await
}

#[cfg(test)]
#[path = "used_results_tests.rs"]
mod tests;
