use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use super::{PendingVerdict, SavedJudgment};
use crate::store::persistence::PersistError;
use crate::store::persistence::lessons_repo::LessonsDb;

pub const DECIDED_BY: &str = "lesson_receipt";

#[derive(sqlx::FromRow)]
struct ReceiptRow {
    supplied_item_id: i64,
    verdict: String,
    source: String,
    evidence: Value,
}

impl ReceiptRow {
    fn judgment(self) -> SavedJudgment {
        let of = |key: &str| self.evidence.get(key).and_then(Value::as_str);
        let rationale = match (self.verdict.as_str(), of("action"), of("moment")) {
            ("used", Some(action), _) => format!("After it got this, the session ran {action}."),
            ("ignored", Some(action), _) => {
                format!("The lesson forbids {action}, and the session ran it after that.")
            }
            (_, _, Some(moment)) => {
                format!("The {moment} this is about never came up before the next message.")
            }
            _ => "The session's own tool calls settle this.".to_owned(),
        };
        SavedJudgment {
            verdict: self.verdict,
            rationale,
            evidence: format!("{} {}", self.source, self.evidence),
            model: DECIDED_BY.to_owned(),
            question_set: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, sqlx::FromRow)]
pub struct ReceiptFigure {
    pub item_kind: String,
    pub route: String,
    pub sampled: bool,
    pub source: String,
    pub state: String,
    pub settled: bool,
    pub supplies: i64,
    pub sessions: i64,
    pub exposed: i64,
    pub applied: i64,
    pub accessed: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, sqlx::FromRow)]
pub struct DrawFigure {
    pub stage: String,
    pub holds: i64,
    pub drawn: i64,
    pub arrived: i64,
    pub exposed: i64,
    pub settled: i64,
    pub used: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, sqlx::FromRow)]
pub struct ItemReceipt {
    pub supplied_item_id: i64,
    pub revision: i32,
    pub verdict: Option<String>,
    pub unsettled: Option<String>,
    pub available_at: DateTime<Utc>,
    pub writer: String,
    pub source: String,
    pub source_key: String,
    pub exposed_at: Option<DateTime<Utc>>,
    pub applicable: Option<bool>,
    pub both_ways: Option<bool>,
    pub followed: Option<bool>,
    pub before_supply: Option<bool>,
    pub accessed: Option<bool>,
    pub action_failed: Option<bool>,
    pub corrected: Option<bool>,
    pub evidence: Value,
}

impl LessonsDb<'_> {
    pub async fn receipt_figures(
        self,
        since: DateTime<Utc>,
    ) -> Result<Vec<ReceiptFigure>, PersistError> {
        Ok(sqlx::query_as(include_str!("receipt_figures.sql"))
            .bind(since)
            .fetch_all(self.pool())
            .await?)
    }

    pub async fn lesson_draw_figures(
        self,
        since: DateTime<Utc>,
    ) -> Result<Vec<DrawFigure>, PersistError> {
        Ok(sqlx::query_as(include_str!("draw_figures.sql"))
            .bind(since)
            .fetch_all(self.pool())
            .await?)
    }

    pub async fn item_receipts(
        self,
        items: &[i64],
    ) -> Result<HashMap<i64, ItemReceipt>, PersistError> {
        let rows: Vec<ItemReceipt> = sqlx::query_as(
            "SELECT g.supplied_item_id, g.revision, g.verdict, g.unsettled, g.available_at, g.writer,
                    g.source, g.source_key, g.exposed_at, g.applicable, g.both_ways, g.followed,
                    g.before_supply, g.accessed, g.action_failed,
                    CASE WHEN c.corrected_at IS NOT NULL THEN true END AS corrected, g.evidence
               FROM decisions.lesson_receipts g
               LEFT JOIN decisions.corrected_supplies c ON c.supplied_item_id = g.supplied_item_id
              WHERE g.supplied_item_id = ANY ($1)",
        )
        .bind(items)
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.supplied_item_id, row))
            .collect())
    }

    pub(crate) async fn attach_receipts(
        self,
        items: &mut [PendingVerdict],
    ) -> Result<(), PersistError> {
        let ids: Vec<i64> = items.iter().map(|item| item.item_id).collect();
        let rows: Vec<ReceiptRow> = sqlx::query_as(
            "SELECT supplied_item_id, verdict, source, evidence
               FROM decisions.lesson_receipts
              WHERE supplied_item_id = ANY ($1) AND verdict IS NOT NULL",
        )
        .bind(ids)
        .fetch_all(self.pool())
        .await?;
        let mut found: HashMap<i64, SavedJudgment> = rows
            .into_iter()
            .map(|row| (row.supplied_item_id, row.judgment()))
            .collect();
        for item in items {
            item.receipt = found.remove(&item.item_id);
        }
        Ok(())
    }
}
