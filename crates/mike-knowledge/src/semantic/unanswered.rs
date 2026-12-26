use std::collections::HashMap;

use crate::llm::decisions::point::Decider;

const UNANSWERED_SQL: &str = include_str!("unanswered.sql");

#[derive(Debug, Clone, Default)]
pub struct Unanswered(HashMap<i64, i64>);

impl Unanswered {
    pub async fn read(decider: Option<&Decider>) -> Self {
        let Some(decider) = decider.filter(|d| d.applies()) else {
            return Self::default();
        };
        let rows = crate::metrics::time_db("unanswered_decision_items", async {
            sqlx::query_as::<_, (i64, i64)>(UNANSWERED_SQL)
                .bind(decider.point)
                .fetch_all(decider.persist().pool())
                .await
        })
        .await;
        match rows {
            Ok(rows) => Self(rows.into_iter().collect()),
            Err(error) => {
                tracing::warn!(%error, point = decider.point, "decisions: unanswered items were not read");
                Self::default()
            }
        }
    }

    pub fn tries(&self, item: i64) -> i64 {
        self.0.get(&item).copied().unwrap_or(0)
    }

    pub fn room_for(&self, batch: i64) -> i64 {
        batch.saturating_add(i64::try_from(self.0.len()).unwrap_or(i64::MAX))
    }

    pub fn asked_last<T>(&self, mut items: Vec<T>, id: fn(&T) -> i64, batch: i64) -> Vec<T> {
        items.sort_by_key(|item| self.tries(id(item)));
        items.truncate(usize::try_from(batch).unwrap_or(usize::MAX));
        items
    }
}

#[cfg(test)]
impl Unanswered {
    pub fn after(tries: &[(i64, i64)]) -> Self {
        Self(tries.iter().copied().collect())
    }
}

#[cfg(test)]
#[path = "tests/unanswered_tests.rs"]
mod tests;
