use std::collections::BTreeSet;

use uuid::Uuid;

use crate::llm::decisions::trace::SourceRef;
use crate::store::persistence::PersistHandle;

const SOURCES_SQL: &str = include_str!("sources.sql");
const FOLLOWED: [&str; 5] = ["session", "turn", "request", "lesson", "message"];
const DOCUMENT: &str = "document";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, sqlx::FromRow)]
pub struct Row {
    pub reference: Option<String>,
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Behind {
    pub asked_in: Option<i64>,
    pub sources: Vec<SourceRef>,
}

impl Behind {
    pub fn unread(references: &[String]) -> Self {
        Self {
            asked_in: None,
            sources: named(references, &[]),
        }
    }
}

pub fn source(kind: &'static str, id: impl ToString) -> SourceRef {
    SourceRef {
        kind,
        id: id.to_string(),
        revision: None,
        happened_at: None,
        available_at: None,
    }
}

fn asked_in(rows: &[Row]) -> Option<i64> {
    rows.iter()
        .find(|row| row.reference.is_none() && row.kind == "session")
        .and_then(|row| row.id.parse().ok())
}

fn is_only_who_searched(row: &Row, asked_in_a_turn: bool) -> bool {
    asked_in_a_turn && row.reference.is_none() && row.kind == "session"
}

fn named(references: &[String], rows: &[Row]) -> Vec<SourceRef> {
    let asked_in_a_turn = rows
        .iter()
        .any(|row| row.reference.is_none() && row.kind == "turn");
    let followed: BTreeSet<(&'static str, &str)> = rows
        .iter()
        .filter(|row| !is_only_who_searched(row, asked_in_a_turn))
        .filter_map(|row| {
            let kind = FOLLOWED.into_iter().find(|kind| *kind == row.kind)?;
            Some((kind, row.id.as_str()))
        })
        .collect();
    let found: BTreeSet<&str> = rows
        .iter()
        .filter_map(|row| row.reference.as_deref())
        .collect();
    let others: BTreeSet<&str> = references
        .iter()
        .map(String::as_str)
        .filter(|reference| !found.contains(reference))
        .collect();
    followed
        .into_iter()
        .chain(others.into_iter().map(|reference| (DOCUMENT, reference)))
        .map(|(kind, id)| source(kind, id))
        .collect()
}

pub async fn behind(
    persist: &PersistHandle,
    references: &[String],
    caller: Option<Uuid>,
) -> Behind {
    let rows = crate::metrics::time_db("search_result_sources", async {
        sqlx::query_as::<_, Row>(SOURCES_SQL)
            .bind(references)
            .bind(caller)
            .fetch_all(persist.pool())
            .await
    })
    .await
    .unwrap_or_else(|error| {
        tracing::warn!(%error, "search_events: whose text the results show was not read");
        Vec::new()
    });
    Behind {
        asked_in: asked_in(&rows),
        sources: named(references, &rows),
    }
}

#[cfg(test)]
#[path = "sources_tests.rs"]
mod tests;
