use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::store::persistence::PersistError;

pub const EXPORT_FORMAT: &str = "mike-decisions-v1";

const PAGE: &str = include_str!("sql/export_page.sql");
const PAGE_ROWS: i64 = 2_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportOf<'a> {
    pub since: DateTime<Utc>,
    pub point: Option<&'a str>,
    pub with_outcomes: bool,
    pub with_text: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Exported {
    pub rows: Vec<Value>,
    pub left_out: usize,
}

impl super::DecisionStore<'_> {
    pub async fn export_decisions(&self, of: &ExportOf<'_>) -> Result<Exported, PersistError> {
        let mut exported = Exported::default();
        let mut after = 0_i64;
        loop {
            let page = self.export_page(of, after).await?;
            let Some((last, _)) = page.last() else {
                return Ok(exported);
            };
            after = *last;
            let on_the_page = page.len();
            let rows = exported.rows.len();
            exported
                .rows
                .extend(page.into_iter().filter_map(|(_, line)| line));
            exported.left_out += on_the_page - (exported.rows.len() - rows);
        }
    }

    async fn export_page(
        &self,
        of: &ExportOf<'_>,
        after: i64,
    ) -> Result<Vec<(i64, Option<Value>)>, PersistError> {
        crate::metrics::time_db("export_decisions", async move {
            Ok(sqlx::query_as(PAGE)
                .bind(after)
                .bind(of.since)
                .bind(of.point)
                .bind(PAGE_ROWS)
                .bind(EXPORT_FORMAT)
                .bind(of.with_outcomes)
                .bind(of.with_text)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn decision_source_refs(&self, prefix: &str) -> Result<Vec<String>, PersistError> {
        crate::metrics::time_db("decision_source_refs", async move {
            Ok(sqlx::query_scalar::<_, String>(
                "SELECT source_ref FROM decisions.records WHERE source_ref LIKE $1 || '%'",
            )
            .bind(prefix)
            .fetch_all(self.0.pool())
            .await?)
        })
        .await
    }
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
