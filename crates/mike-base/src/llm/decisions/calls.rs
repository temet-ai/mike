use chrono::{DateTime, Utc};

use super::export::Exported;
use crate::store::persistence::PersistError;

const PICKED: &str = include_str!("sql/calls_picked.sql");
const PAGE: &str = include_str!("sql/calls_page.sql");
const AT_ONCE: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallsOf<'a> {
    pub since: DateTime<Utc>,
    pub newest_of_each_point: i64,
    pub and_these: &'a [i64],
}

impl super::DecisionStore<'_> {
    pub async fn calls_with_text(&self, of: &CallsOf<'_>) -> Result<Exported, PersistError> {
        let picked = self.calls_picked(of).await?;
        let mut calls = Exported::default();
        for ids in picked.chunks(AT_ONCE) {
            let page = crate::metrics::time_db("calls_page", async move {
                Ok::<_, PersistError>(
                    sqlx::query_scalar(PAGE)
                        .bind(ids)
                        .fetch_all(self.0.pool())
                        .await?,
                )
            })
            .await?;
            calls.rows.extend(page);
        }
        calls.left_out = picked.len() - calls.rows.len();
        Ok(calls)
    }

    async fn calls_picked(&self, of: &CallsOf<'_>) -> Result<Vec<i64>, PersistError> {
        crate::metrics::time_db("calls_picked", async move {
            Ok(sqlx::query_scalar(PICKED)
                .bind(of.since)
                .bind(of.newest_of_each_point)
                .bind(of.and_these)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }
}

#[cfg(test)]
#[path = "calls_tests.rs"]
mod tests;
