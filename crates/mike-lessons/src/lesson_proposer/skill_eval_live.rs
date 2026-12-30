use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::asked_for::{asks_for, only_one_asked_for};
use super::catalog::{LISTING_MARKER, listing_of};
use super::numbers::{History, Loaded, of_message};
use super::pick::{
    CONSUMER, NONE_KEY, POINT, QUESTION_SET, destination, question, question_key, shown_message,
    state,
};
use super::rounds::{self, Skill};
use crate::llm::decisions::learning::gather::earliest;
use crate::llm::decisions::learning::training_set::Example;
use crate::llm::decisions::learning::{
    NewExample, Synced, axis_of, made_from, origin_read, upsert_examples,
};
use crate::llm::decisions::likeness::without_mentions;
use crate::llm::decisions::seen::observe_examples;
use crate::llm::decisions::trace::{Delivery, confirm};
use crate::memory_keeper::resolve_text::typed_text;
use crate::store::persistence::{PersistError, PersistHandle};

const DUE_SQL: &str = include_str!("skill_eval_live.sql");
const ASKED_SQL: &str = include_str!("skill_eval_asked_for.sql");
const EARLIER_LOADS_SQL: &str = "SELECT u.session_id, u.input ->> 'skill' AS skill, u.created_at
  FROM tools.uses u
 WHERE u.tool_name = 'Skill' AND u.created_at >= $1 AND u.created_at < $2
   AND COALESCE(u.input ->> 'skill', '') <> ''";
const DECIDED_DRAFTS_SQL: &str = "SELECT id, evaluated_at FROM memory.skill_drafts
 WHERE evaluated_at >= $1 AND eval ? 'trigger'";
const HISTORY_DAYS: i64 = 90;
const CONFIRMED_DAYS: i64 = 3;
const COUNTED_DAYS: i64 = 30;
const TURNS_PER_PAGE: i64 = 40;
const MOST_ASKED: i64 = 400;
const LATEST_CLOSE_HOURS: i64 = 12;

static SWEPT_AT: Mutex<Option<DateTime<Utc>>> = Mutex::new(None);

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Load {
    pub session_id: i64,
    pub skill: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Due {
    pub turn_id: i64,
    pub session_id: i64,
    pub family: String,
    pub asked_at: DateTime<Utc>,
    pub user_prompt: Option<String>,
    pub opened_by: Option<String>,
    pub skill: String,
    pub use_id: String,
    pub loaded_at: DateTime<Utc>,
    pub applied_at: Option<DateTime<Utc>>,
    pub project: String,
    pub listing: Option<Value>,
}

impl Due {
    fn source_key(&self) -> String {
        if self.use_id.is_empty() {
            format!("turn:{}", self.turn_id)
        } else {
            format!("tool_use:{}", self.use_id)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    NamedByOperator,
    Applied,
    LoadedOnly,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NamedByOperator => "skill_named",
            Self::Applied => "skill_applied",
            Self::LoadedOnly => "skill_loaded",
        }
    }

    fn version(self) -> i32 {
        match self {
            Self::NamedByOperator => 2,
            Self::Applied | Self::LoadedOnly => 1,
        }
    }

    fn writer(self) -> &'static str {
        match self {
            Self::NamedByOperator => "operator",
            Self::Applied | Self::LoadedOnly => "session",
        }
    }
}

pub fn history(loads: &[Load], before: DateTime<Utc>, session: Option<i64>) -> History {
    let mut sessions: BTreeMap<&str, BTreeSet<i64>> = BTreeMap::new();
    let mut here: BTreeSet<&str> = BTreeSet::new();
    let from = before - Duration::days(COUNTED_DAYS);
    for load in loads.iter().filter(|load| load.created_at < before) {
        if session == Some(load.session_id) {
            here.insert(&load.skill);
        } else if load.created_at >= from {
            sessions
                .entry(&load.skill)
                .or_default()
                .insert(load.session_id);
        }
    }
    sessions
        .keys()
        .chain(&here)
        .map(|skill| {
            let loaded = Loaded {
                sessions: sessions.get(skill).map_or(0, |s| s.len() as i64),
                in_this_session: here.contains(skill),
            };
            ((*skill).to_owned(), loaded)
        })
        .collect()
}

async fn loads_between(
    persist: &PersistHandle,
    from: DateTime<Utc>,
    before: DateTime<Utc>,
) -> Result<Vec<Load>, PersistError> {
    Ok(crate::metrics::time_db("skill_loads_between", async move {
        sqlx::query_as::<_, Load>(EARLIER_LOADS_SQL)
            .bind(from)
            .bind(before)
            .fetch_all(persist.pool())
            .await
    })
    .await?)
}

pub async fn loads_before(persist: &PersistHandle, now: DateTime<Utc>) -> History {
    match loads_between(persist, now - Duration::days(COUNTED_DAYS), now).await {
        Ok(loads) => history(&loads, now, None),
        Err(error) => {
            tracing::warn!(%error, "skill_trigger: earlier skill loads were not read");
            History::new()
        }
    }
}

pub fn short_name(skill: &str) -> &str {
    skill.rsplit(':').next().unwrap_or(skill)
}

pub fn source_of(due: &Due, message: &str) -> Source {
    if asks_for(message, &due.skill) && due.opened_by.as_deref() == Some("operator") {
        Source::NamedByOperator
    } else if due.applied_at.is_some() {
        Source::Applied
    } else {
        Source::LoadedOnly
    }
}

fn known_at(due: &Due, source: Source) -> DateTime<Utc> {
    match source {
        Source::Applied => due.applied_at.unwrap_or(due.loaded_at),
        Source::NamedByOperator | Source::LoadedOnly => due.loaded_at,
    }
}

fn skills_offered(due: &Due) -> Vec<Skill> {
    due.listing
        .as_ref()
        .map(listing_of)
        .unwrap_or_default()
        .into_iter()
        .filter(|skill| skill.folder != NONE_KEY && !skill.folder.contains('/'))
        .map(|skill| (skill.folder, skill.description))
        .collect()
}

pub fn examples(due: &Due, loads: &[Load]) -> Vec<NewExample> {
    let skills = skills_offered(due);
    let message = due.user_prompt.as_deref().and_then(typed_text);
    let Some(message) = message.filter(|_| skills.iter().any(|(name, _)| *name == due.skill))
    else {
        return Vec::new();
    };
    let source = source_of(due, &message);
    let unnamed = [due.skill.as_str(), short_name(&due.skill)]
        .into_iter()
        .fold(message, |text, name| without_mentions(&text, name));
    let shown = shown_message(&unnamed);
    let earlier = history(loads, due.asked_at, Some(due.session_id));
    let key = question_key(1);
    let round = |(number, skills): (usize, Vec<Skill>)| {
        let is_here = skills.iter().any(|(name, _)| *name == due.skill);
        NewExample {
            point: POINT.to_owned(),
            variant: QUESTION_SET.to_owned(),
            axis: axis_of(&key),
            item_key: format!("turn:{}/skill/round:{number}", due.turn_id),
            group_key: due.family.clone(),
            session_id: Some(due.session_id),
            decided_at: due.asked_at,
            available_at: known_at(due, source),
            features: of_message(&shown, &skills, &earlier),
            target: if is_here {
                due.skill.as_str()
            } else {
                NONE_KEY
            }
            .to_owned(),
            incumbent: None,
            ask: Some(made_from(
                json!({
                    "state": state(&due.project, &[&unnamed]),
                    "questions": { &key: question(&skills, 1) },
                }),
                [origin_read(
                    "turn",
                    due.turn_id,
                    due.user_prompt.as_deref().unwrap_or_default(),
                )],
            )),
            writer: source.writer().to_owned(),
            source: source.as_str().to_owned(),
            source_version: source.version(),
            source_key: due.source_key(),
        }
    };
    rounds::split(&skills)
        .into_iter()
        .zip(1..)
        .map(|(skills, number)| round((number, skills)))
        .collect()
}

pub fn of_turns(due: &[Due], loads: &[Load]) -> Vec<NewExample> {
    let mut turns: BTreeMap<i64, Vec<&Due>> = BTreeMap::new();
    for load in due {
        turns.entry(load.turn_id).or_default().push(load);
    }
    turns
        .into_values()
        .flat_map(|loaded| match loaded.as_slice() {
            [only] => examples(only, loads),
            several => {
                let mut named = several
                    .iter()
                    .map(|load| examples(load, loads))
                    .filter(|rows| {
                        rows.first()
                            .is_some_and(|row| row.source == Source::NamedByOperator.as_str())
                    });
                match (named.next(), named.next()) {
                    (Some(only), None) => only,
                    _ => Vec::new(),
                }
            }
        })
        .collect()
}

pub fn never_loaded(asked: Due) -> Option<Due> {
    let message = asked.user_prompt.as_deref().and_then(typed_text)?;
    let skills = skills_offered(&asked);
    let names = skills.iter().map(|(name, _)| name.as_str());
    let skill = only_one_asked_for(&message, names)?.to_owned();
    Some(Due { skill, ..asked })
}

async fn unanswered_requests(
    persist: &PersistHandle,
    (since, now): (DateTime<Utc>, DateTime<Utc>),
    only: Option<&[i64]>,
) -> Result<Vec<NewExample>, PersistError> {
    let asked: Vec<Due> = crate::metrics::time_db("skill_trigger_asked_for", async move {
        sqlx::query_as(ASKED_SQL)
            .bind(since)
            .bind(QUESTION_SET)
            .bind(MOST_ASKED)
            .bind(LISTING_MARKER)
            .bind(only)
            .fetch_all(persist.background_pool())
            .await
    })
    .await?;
    let asked: Vec<Due> = asked.into_iter().filter_map(never_loaded).collect();
    let Some(first) = asked.iter().map(|due| due.asked_at).min() else {
        return Ok(Vec::new());
    };
    let loads = loads_between(persist, first - Duration::days(COUNTED_DAYS), now).await?;
    Ok(asked.iter().flat_map(|due| examples(due, &loads)).collect())
}

async fn learn_from_unanswered_requests(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let examples = unanswered_requests(persist, (since, now), None).await?;
    observe_examples(persist, examples.iter().map(|row| (row, json!({})))).await?;
    upsert_examples(persist, &examples).await
}

async fn confirm_decided_drafts(
    persist: &PersistHandle,
    now: DateTime<Utc>,
) -> Result<u64, PersistError> {
    let decided = crate::metrics::time_db("skill_drafts_decided", async move {
        sqlx::query_as::<_, (i64, DateTime<Utc>)>(DECIDED_DRAFTS_SQL)
            .bind(now - Duration::days(CONFIRMED_DAYS))
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    let deliveries: Vec<Delivery> = decided
        .into_iter()
        .map(|(draft, at)| Delivery::arrived(CONSUMER, destination(draft), destination(draft), at))
        .collect();
    confirm(persist, &deliveries).await
}

async fn due_before(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    (turn, only): (i64, Option<&[i64]>),
) -> Result<Vec<Due>, PersistError> {
    Ok(crate::metrics::time_db("skill_trigger_due", async move {
        sqlx::query_as::<_, Due>(DUE_SQL)
            .bind(since)
            .bind(QUESTION_SET)
            .bind(TURNS_PER_PAGE)
            .bind(LISTING_MARKER)
            .bind(turn)
            .bind(only)
            .fetch_all(persist.pool())
            .await
    })
    .await?)
}

pub async fn sync_skill_trigger_examples(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let now = Utc::now();
    let swept = *SWEPT_AT.lock().unwrap_or_else(PoisonError::into_inner);
    let since = swept.map_or(now - Duration::days(HISTORY_DAYS), |at| {
        at - Duration::hours(LATEST_CLOSE_HOURS)
    });
    confirm_decided_drafts(persist, now).await?;
    let synced = sync_since(persist, since, now).await?;
    let synced = synced.and(learn_from_unanswered_requests(persist, since, now).await?);
    *SWEPT_AT.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
    Ok(synced)
}

pub async fn sync_since(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let mut synced = Synced::default();
    let mut before = i64::MAX;
    let mut loads = None;
    loop {
        let due = due_before(persist, since, (before, None)).await?;
        let Some(oldest) = due.iter().map(|due| due.turn_id).min() else {
            return Ok(synced);
        };
        before = oldest;
        if loads.is_none() {
            let from = since - Duration::days(COUNTED_DAYS);
            loads = Some(loads_between(persist, from, now).await?);
        }
        let examples = of_turns(&due, loads.as_deref().unwrap_or_default());
        tracing::debug!(
            loads = due.len(),
            examples = examples.len(),
            "skill_trigger: examples"
        );
        observe_examples(persist, examples.iter().map(|row| (row, json!({})))).await?;
        synced = synced.and(upsert_examples(persist, &examples).await?);
    }
}

fn turn_of(item_key: &str) -> Option<i64> {
    let (turn, _) = item_key.strip_prefix("turn:")?.split_once('/')?;
    turn.parse().ok()
}

pub async fn read_again(
    persist: &PersistHandle,
    wanted: &[Example],
) -> Result<Vec<NewExample>, PersistError> {
    let Some(since) = earliest(wanted, POINT) else {
        return Ok(Vec::new());
    };
    let now = Utc::now();
    let turns: BTreeSet<i64> = wanted
        .iter()
        .filter_map(|one| turn_of(&one.item_key))
        .collect();
    let turns: Vec<i64> = turns.into_iter().collect();
    let mut found = unanswered_requests(persist, (since, now), Some(&turns)).await?;
    let loads = loads_between(persist, since - Duration::days(COUNTED_DAYS), now).await?;
    let mut before = i64::MAX;
    loop {
        let due = due_before(persist, since, (before, Some(&turns))).await?;
        let Some(oldest) = due.iter().map(|due| due.turn_id).min() else {
            return Ok(found);
        };
        before = oldest;
        found.extend(of_turns(&due, &loads));
    }
}

#[cfg(test)]
#[path = "skill_eval_live_tests.rs"]
mod tests;
