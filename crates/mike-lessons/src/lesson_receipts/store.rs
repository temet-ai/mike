use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::action::bare_tool;
use super::moment::Vocabulary;
use super::settle::{self, Call, GitMove, Receipt};
use crate::judge_worker::supply_verdict::traced::{CONSUMER, stored_as};
use crate::llm::decisions::trace::Delivery;
use crate::store::persistence::PersistError;
use crate::store::persistence::lessons_repo::LessonsDb;

const DUE: &str = include_str!("due.sql");
const CALLS: &str = include_str!("calls.sql");
const MENTIONS: &str = include_str!("mentions.sql");
const WRITE: &str = include_str!("write.sql");
const REPOSITORIES: &str =
    "SELECT DISTINCT regexp_replace(rtrim(project_path, '/'), '^.*/', '') AS name
   FROM projects.projects WHERE project_path LIKE '/%' ORDER BY name";
const LEGACY_DRAWS: &str = include_str!("legacy_draws.sql");
const LEGACY_DAYS: i64 = 45;
const TOOLS: &str = include_str!("tools.sql");
pub const SOURCES: [&str; 4] = [
    settle::LESSON_ACTION,
    settle::LESSON_MOMENT,
    settle::CARD_THREAD,
    settle::TOPIC_RECALL,
];

#[derive(Debug, Clone, sqlx::FromRow)]
pub(super) struct Due {
    pub item_id: i64,
    pub item_kind: String,
    pub item_text: String,
    pub slug: Option<String>,
    pub session_id: i64,
    pub request_id: i64,
    pub agent: Option<String>,
    pub turn_id: i64,
    pub turns: Vec<i64>,
    pub closed: bool,
    pub closed_at: DateTime<Utc>,
    pub seen_in: Option<i64>,
    pub exposed_at: Option<DateTime<Utc>>,
    pub unfinished: i64,
    pub hand_verdict: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct Span<'a> {
    pub key: i64,
    pub session_id: i64,
    pub request_id: i64,
    pub carrier_id: Option<i64>,
    pub carrier_turn: Option<i64>,
    pub agent: Option<&'a str>,
    pub turns: &'a [i64],
    pub until: Option<DateTime<Utc>>,
}

impl Due {
    pub(super) fn span(&self) -> Span<'_> {
        Span {
            key: self.item_id,
            session_id: self.session_id,
            request_id: self.seen_in.unwrap_or(self.request_id),
            carrier_id: Some(self.request_id),
            carrier_turn: Some(self.turn_id),
            agent: self.agent.as_deref(),
            turns: &self.turns,
            until: None,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Calls {
    pub seen: Vec<Call>,
    pub earlier_in_turn: Vec<i64>,
    pub after: Vec<Call>,
    pub proven: Vec<GitMove>,
}

#[derive(sqlx::FromRow)]
struct CallRow {
    key: i64,
    use_id: i64,
    request_id: i64,
    at: DateTime<Utc>,
    tool: String,
    command: Option<String>,
    slug: Option<String>,
    failed: Option<bool>,
    phase: String,
    earlier_in_turn: bool,
    did: Vec<String>,
    event_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Wanted {
    pub key: i64,
    pub kind: &'static str,
    pub text: String,
}

#[derive(sqlx::FromRow)]
struct MentionRow {
    key: i64,
    kind: String,
    wanted: String,
    seen: bool,
}

#[derive(Debug, Default)]
pub(super) struct Mentions(HashMap<(i64, String, String), bool>);

impl Mentions {
    pub(super) fn of(&self, key: i64, kind: &str, text: &str) -> Option<bool> {
        self.0
            .get(&(key, kind.to_owned(), text.to_owned()))
            .copied()
    }
}

pub(super) struct Written<'a> {
    pub due: &'a Due,
    pub receipt: &'a Receipt,
}

impl Written<'_> {
    fn row(&self) -> Value {
        let Receipt {
            result,
            source,
            source_key,
            applicable,
            both_ways,
            followed,
            before_supply,
            accessed,
            action_failed,
            evidence,
        } = self.receipt;
        json!({
            "supplied_item_id": self.due.item_id,
            "verdict": result.ok().map(settle::Verdict::as_str),
            "unsettled": result.err().map(settle::Unsettled::as_str),
            "closed_at": self.due.closed_at,
            "source": source,
            "source_key": source_key,
            "exposed_at": self.due.exposed_at,
            "applicable": applicable,
            "both_ways": both_ways,
            "followed": followed,
            "before_supply": before_supply,
            "accessed": accessed,
            "action_failed": action_failed,
            "evidence": evidence,
        })
    }
}

impl LessonsDb<'_> {
    pub(super) async fn receipts_due(
        self,
        limit: i64,
        closed_before: DateTime<Utc>,
        only: Option<&[i64]>,
    ) -> Result<Vec<Due>, PersistError> {
        crate::metrics::time_db("lesson_receipts_due", async move {
            Ok(sqlx::query_as(DUE)
                .bind(limit)
                .bind(closed_before)
                .bind(&SOURCES[..])
                .bind(only)
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }

    pub(super) async fn receipt_calls(
        self,
        spans: &[Span<'_>],
        wanted: &[(i64, String)],
    ) -> Result<HashMap<i64, Calls>, PersistError> {
        let mut found: HashMap<i64, Calls> = HashMap::new();
        if wanted.is_empty() {
            return Ok(found);
        }
        let keys: Vec<i64> = wanted.iter().map(|(key, _)| *key).collect();
        let texts: Vec<&str> = wanted.iter().map(|(_, text)| text.as_str()).collect();
        let rows: Vec<CallRow> = crate::metrics::time_db("lesson_receipt_calls", async move {
            sqlx::query_as(CALLS)
                .bind(json!(spans))
                .bind(keys)
                .bind(texts)
                .fetch_all(self.pool())
                .await
        })
        .await?;
        for row in rows {
            let calls = found.entry(row.key).or_default();
            if row.earlier_in_turn {
                calls.earlier_in_turn.push(row.use_id);
            }
            if let Some(event_id) = row.event_id {
                calls.proven.push(GitMove {
                    use_id: row.use_id,
                    did: row.did,
                    event_id,
                });
            }
            let list = if row.phase == "after" {
                &mut calls.after
            } else {
                &mut calls.seen
            };
            list.push(Call {
                use_id: row.use_id,
                request_id: row.request_id,
                at: row.at,
                tool: row.tool,
                command: row.command,
                slug: row.slug,
                failed: row.failed,
                before: row.phase == "before",
            });
        }
        Ok(found)
    }

    pub(super) async fn receipt_mentions(
        self,
        spans: &[Span<'_>],
        wanted: &[Wanted],
    ) -> Result<Mentions, PersistError> {
        if wanted.is_empty() {
            return Ok(Mentions::default());
        }
        let keys: Vec<i64> = wanted.iter().map(|one| one.key).collect();
        let kinds: Vec<&str> = wanted.iter().map(|one| one.kind).collect();
        let texts: Vec<&str> = wanted.iter().map(|one| one.text.as_str()).collect();
        let rows: Vec<MentionRow> =
            crate::metrics::time_db("lesson_receipt_mentions", async move {
                sqlx::query_as(MENTIONS)
                    .bind(json!(spans))
                    .bind(keys)
                    .bind(kinds)
                    .bind(texts)
                    .fetch_all(self.pool())
                    .await
            })
            .await?;
        Ok(Mentions(
            rows.into_iter()
                .map(|row| ((row.key, row.kind, row.wanted), row.seen))
                .collect(),
        ))
    }

    pub(super) async fn write_receipts(
        self,
        written: &[Written<'_>],
        now: DateTime<Utc>,
    ) -> Result<Vec<Option<String>>, PersistError> {
        let rows = Value::Array(written.iter().map(Written::row).collect());
        crate::metrics::time_db("write_lesson_receipts", async move {
            Ok(sqlx::query_scalar(WRITE)
                .bind(rows)
                .bind(now)
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }

    pub(super) async fn keep_legacy_draws(self, now: DateTime<Utc>) -> Result<u64, PersistError> {
        crate::metrics::time_db("legacy_lesson_draws", async move {
            Ok(sqlx::query(LEGACY_DRAWS)
                .bind(now - Duration::days(LEGACY_DAYS))
                .execute(self.pool())
                .await?
                .rows_affected())
        })
        .await
    }

    pub(super) async fn verdicts_to_confirm(self) -> Result<Vec<Delivery>, PersistError> {
        let rows: Vec<(i64, Uuid, DateTime<Utc>)> = sqlx::query_as(
            "SELECT DISTINCT v.supplied_item_id, v.decision_attempt, v.judged_at
               FROM decisions.effects e
               JOIN memory.supplied_item_verdicts v ON v.decision_attempt = e.attempt_id
              WHERE e.consumer = $1 AND e.status = 'intended'",
        )
        .bind(CONSUMER)
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|(item, attempt, at)| {
                let stored = stored_as(item, attempt);
                Delivery::arrived(CONSUMER, stored.clone(), stored, at)
            })
            .collect())
    }

    pub(crate) async fn vocabulary(self) -> Result<Vocabulary, PersistError> {
        let mut repositories: Vec<String> = sqlx::query_scalar(REPOSITORIES)
            .fetch_all(self.pool())
            .await?;
        repositories.retain(|name| name.len() > 2);
        repositories.sort_by_key(|name| std::cmp::Reverse(name.len()));
        let tools: Vec<String> = sqlx::query_scalar(TOOLS).fetch_all(self.pool()).await?;
        Ok(Vocabulary {
            repositories,
            tools: tools
                .iter()
                .map(|name| bare_tool(name).to_owned())
                .collect(),
        })
    }
}
