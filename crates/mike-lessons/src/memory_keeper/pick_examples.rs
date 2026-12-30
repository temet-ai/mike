use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::types::Json;
use uuid::Uuid;

use super::pick::{
    ABOUT, NONE_KEY, POINT, QUESTION, QUESTION_SET, effective_about, effective_thread,
};
use super::pick_named::is_named;
use super::pick_numbers::{Tie, Ties, of_any, of_the_choice};
use super::pick_outcome::confirm_sent_cards;
use crate::llm::decisions::Answer;
use crate::llm::decisions::ask_of_record::{RecordKey, ask_of_record};
use crate::llm::decisions::learning::hydrate::{Rebuilder, Rebuilding};
use crate::llm::decisions::learning::text::{DIGEST, digest_of, made_from, origin_there};
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced};
use crate::llm::decisions::likeness::{short_hash, without_mentions};
use crate::llm::decisions::seen::observe_examples;
use crate::llm::decisions::store;
use crate::store::persistence::{PersistError, PersistHandle};

const SETTLED_SQL: &str = include_str!("pick_settled.sql");
const HISTORY_DAYS: i64 = 60;
const SOURCE_VERSION: i32 = 1;
const LONG_ENOUGH_TO_BE_ONE_TASK: usize = 80;
const NAMED_IN: &str = "turn:";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Named,
    Opened,
    OpenedAnother,
    Checkpointed,
    CheckpointedAnother,
    Started,
}

impl Source {
    pub const ALL: [Self; 6] = [
        Self::Named,
        Self::Opened,
        Self::OpenedAnother,
        Self::Checkpointed,
        Self::CheckpointedAnother,
        Self::Started,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Named => "thread_named",
            Self::Opened => "thread_opened",
            Self::OpenedAnother => "thread_opened_not_offered",
            Self::Checkpointed => "thread_checkpointed",
            Self::CheckpointedAnother => "thread_checkpointed_not_offered",
            Self::Started => "thread_started",
        }
    }

    fn writer(self) -> &'static str {
        match self {
            Self::Named => "operator",
            Self::Opened
            | Self::OpenedAnother
            | Self::Checkpointed
            | Self::CheckpointedAnother
            | Self::Started => "session",
        }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Past {
    pub record_id: i64,
    pub decided_at: DateTime<Utc>,
    pub state: Value,
    pub questions: Value,
    pub answers: Option<Value>,
    pub session_id: i64,
    pub session_uuid: Uuid,
    pub family: String,
    pub turn_id: i64,
    pub opened_by: Option<String>,
    pub ties: Json<BTreeMap<String, StoredTie>>,
    pub threads: Vec<Option<i64>>,
    pub tool: Option<String>,
    pub checkpointed: Option<i64>,
    pub used_slug: Option<String>,
    pub known_at: Option<DateTime<Utc>>,
    pub use_id: Option<String>,
    pub use_row: Option<i64>,
    pub earlier_turns: Vec<i64>,
    pub thread_created_at: Option<DateTime<Utc>>,
    pub had_its_card: bool,
}

#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct StoredTie {
    linked: bool,
    latest: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settled {
    pub source: Source,
    pub right: String,
    pub known_at: DateTime<Utc>,
    pub event: String,
}

pub fn ask_key(session: Uuid, state: &Value) -> String {
    let facts = json!([
        session,
        state["operator_message"],
        state["recent_turns_newest_first"]
    ]);
    format!("ask:{}", short_hash(&facts.to_string()))
}

fn offered(state: &Value) -> Vec<&str> {
    state["candidate_threads"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|card| card["slug"].as_str())
        .collect()
}

fn message(state: &Value) -> &str {
    state["operator_message"].as_str().unwrap_or_default()
}

pub fn settled(past: &Past) -> Option<Settled> {
    named_by_the_operator(past).or_else(|| used_by_the_session(past))
}

fn named_by_the_operator(past: &Past) -> Option<Settled> {
    if past.opened_by.as_deref() != Some("operator") {
        return None;
    }
    let mut named = offered(&past.state)
        .into_iter()
        .filter(|slug| is_named(message(&past.state), slug));
    match (named.next(), named.next()) {
        (Some(only), None) => Some(Settled {
            source: Source::Named,
            right: only.to_owned(),
            known_at: past.decided_at,
            event: format!("{NAMED_IN}{}", past.turn_id),
        }),
        _ => None,
    }
}

fn used_by_the_session(past: &Past) -> Option<Settled> {
    let (tool, slug) = (past.tool.as_deref()?, past.used_slug.as_deref()?);
    let is_new = past.thread_created_at? > past.decided_at;
    let is_offered = offered(&past.state).contains(&slug);
    if !is_offered && is_named(message(&past.state), slug) {
        return None;
    }
    let is_the_only_one = past.checkpointed == Some(1);
    let (source, right) = match (tool, is_new, is_offered) {
        ("work_thread_checkpoint", true, _) if is_the_only_one => (Source::Started, NONE_KEY),
        (_, true, _) => return None,
        _ if past.had_its_card => return None,
        ("work_thread_get", false, true) => (Source::Opened, slug),
        ("work_thread_get", false, false) => (Source::OpenedAnother, NONE_KEY),
        ("work_thread_checkpoint", false, true) if is_the_only_one => (Source::Checkpointed, slug),
        ("work_thread_checkpoint", false, false) if is_the_only_one => {
            (Source::CheckpointedAnother, NONE_KEY)
        }
        _ => return None,
    };
    Some(Settled {
        source,
        right: right.to_owned(),
        known_at: past.known_at?,
        event: format!("tool_use:{}", past.use_id.as_deref()?),
    })
}

fn without_names(state: &Value) -> Value {
    let slugs: Vec<String> = offered(state).into_iter().map(str::to_owned).collect();
    let hide = |text: &str| {
        slugs
            .iter()
            .fold(text.to_owned(), |text, slug| without_mentions(&text, slug))
    };
    let mut masked = state.clone();
    masked["operator_message"] = json!(hide(message(state)));
    masked
}

fn group(past: &Past) -> String {
    let words = message(&past.state).split_whitespace().collect::<Vec<_>>();
    let said = words.join(" ").to_lowercase();
    if said.chars().count() >= LONG_ENOUGH_TO_BE_ONE_TASK {
        format!("said:{}", short_hash(&said))
    } else {
        past.family.clone()
    }
}

fn ties(past: &Past) -> Ties {
    past.ties
        .iter()
        .map(|(slug, tie)| {
            let tie = Tie {
                linked: tie.linked,
                latest: tie.latest,
            };
            (slug.clone(), tie)
        })
        .collect()
}

fn answered_then(past: &Past) -> (Option<String>, Option<String>) {
    let answers = past
        .answers
        .clone()
        .and_then(|answers| serde_json::from_value::<BTreeMap<String, Answer>>(answers).ok());
    let Some(answers) = answers else {
        return (None, None);
    };
    let ask = json!({ "state": past.state });
    (
        effective_thread(&answers, &ask),
        effective_about(&answers, &ask),
    )
}

fn came_from(past: &Past, state: &Value) -> Option<Value> {
    let threads: Vec<i64> = past.threads.iter().copied().collect::<Option<_>>()?;
    let turns = past.earlier_turns.iter().chain([&past.turn_id]);
    let used = past.use_row.map(|row| origin_there("tool_use", row));
    let rows = turns
        .map(|turn| origin_there("turn", turn))
        .chain(threads.iter().map(|id| origin_there("thread", id)))
        .chain(used);
    let ask = json!({ DIGEST: digest_of(state, &past.questions) });
    Some(made_from(ask, rows))
}

fn source_key(past: &Past, settled: &Settled, question: &str) -> String {
    let key = RecordKey {
        event: &settled.event,
        record: past.record_id,
        question,
    };
    key.written()
}

async fn asked_then(
    persist: &PersistHandle,
    source_key: &str,
) -> Result<Option<Value>, PersistError> {
    let Some(key) = RecordKey::read(source_key) else {
        return Ok(None);
    };
    let mut ask = ask_of_record(persist, POINT, key).await?;
    if key.event.starts_with(NAMED_IN)
        && let Some(ask) = &mut ask
    {
        ask["state"] = without_names(&ask["state"]);
    }
    Ok(ask)
}

fn rebuilt<'a>(persist: &'a PersistHandle, source_key: &'a str) -> Rebuilding<'a> {
    Box::pin(asked_then(persist, source_key))
}

pub fn rebuilders() -> Vec<Rebuilder> {
    Source::ALL
        .map(|source| Rebuilder {
            source: source.as_str(),
            source_version: SOURCE_VERSION,
            rebuild: rebuilt,
        })
        .to_vec()
}

pub fn examples(past: &Past) -> Vec<NewExample> {
    let Some(settled) = settled(past) else {
        return Vec::new();
    };
    let is_masked = settled.source == Source::Named;
    let state = if is_masked {
        without_names(&past.state)
    } else {
        past.state.clone()
    };
    let ties = ties(past);
    let (thread, about) = if is_masked {
        (None, None)
    } else {
        answered_then(past)
    };
    let Some(ask) = came_from(past, &state) else {
        return Vec::new();
    };
    let example =
        |axis: &str, features: Value, target: String, incumbent: Option<String>| NewExample {
            point: POINT.to_owned(),
            variant: QUESTION_SET.to_owned(),
            axis: axis.to_owned(),
            item_key: ask_key(past.session_uuid, &past.state),
            group_key: group(past),
            session_id: Some(past.session_id),
            decided_at: past.decided_at,
            available_at: settled.known_at,
            features,
            target,
            ask: Some(ask.clone()),
            incumbent,
            writer: settled.source.writer().to_owned(),
            source: settled.source.as_str().to_owned(),
            source_version: SOURCE_VERSION,
            source_key: source_key(past, &settled, axis),
        };
    let mut rows = vec![
        example(
            QUESTION,
            of_the_choice(&state, &ties),
            settled.right.clone(),
            thread,
        ),
        example(
            ABOUT,
            of_any(&state, &ties),
            (settled.right != NONE_KEY).to_string(),
            about,
        ),
    ];
    rows.retain(|row| {
        row.features
            .as_object()
            .is_some_and(|named| !named.is_empty())
    });
    rows
}

fn used(past: &Past) -> Value {
    let slug = past.used_slug.as_deref();
    json!({
        "turn": past.turn_id,
        "used_thread": slug,
        "was_offered": slug.map(|slug| offered(&past.state).contains(&slug)),
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    pub linked: usize,
    pub settled: BTreeMap<&'static str, usize>,
}

impl Seen {
    fn of(past: &[Past]) -> Self {
        let mut seen = Self {
            linked: past.len(),
            ..Self::default()
        };
        for settled in past.iter().filter_map(settled) {
            *seen.settled.entry(settled.source.as_str()).or_default() += 1;
        }
        seen
    }
}

pub async fn past_choices(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<Past>, PersistError> {
    Ok(crate::metrics::time_db("thread_pick_settled", async move {
        sqlx::query_as::<_, Past>(SETTLED_SQL)
            .bind(since)
            .bind(QUESTION_SET)
            .fetch_all(persist.pool())
            .await
    })
    .await?)
}

pub async fn sync_thread_pick_examples(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let since = Utc::now() - Duration::days(HISTORY_DAYS);
    let past = past_choices(persist, since).await?;
    let found: BTreeMap<String, (NewExample, Value)> = past
        .iter()
        .flat_map(|past| examples(past).into_iter().map(|row| (row, used(past))))
        .map(|(row, used)| (format!("{}/{}", row.item_key, row.axis), (row, used)))
        .collect();
    observe_examples(
        persist,
        found.values().map(|(row, used)| (row, used.clone())),
    )
    .await?;
    let mut synced = Synced::default();
    for source in Source::ALL {
        let of_source: Vec<NewExample> = found
            .values()
            .map(|(example, _)| example)
            .filter(|example| example.source == source.as_str())
            .cloned()
            .collect();
        let scope = SyncScope {
            point: POINT.to_owned(),
            source: source.as_str().to_owned(),
            source_version: SOURCE_VERSION,
            since,
        };
        synced = synced.and(
            store(persist)
                .sync_learning_examples(&scope, &of_source)
                .await?,
        );
    }
    let delivered = confirm_sent_cards(persist).await?;
    let seen = Seen::of(&past);
    tracing::debug!(
        linked = seen.linked,
        settled = ?seen.settled,
        ?synced,
        delivered,
        "thread_pick: examples and sent cards"
    );
    Ok(synced)
}

#[cfg(test)]
#[path = "pick_examples_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "pick_examples_db_tests.rs"]
mod db_tests;
