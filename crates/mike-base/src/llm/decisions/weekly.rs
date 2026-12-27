use std::collections::BTreeMap;

use chrono::{DateTime, Datelike as _, Days, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::types::Json;

use crate::store::persistence::PersistError;

pub const WEEKS: u64 = 8;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agreed {
    pub right: i64,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct AnswererWeek {
    #[serde(skip)]
    pub point: String,
    pub answerer: String,
    pub week: NaiveDate,
    pub calls: i64,
    pub latency_p50_ms: Option<f64>,
    pub writers: Json<BTreeMap<String, i64>>,
    pub checked: i64,
    pub checked_right: i64,
    pub labelled: i64,
    pub labelled_right: i64,
    pub unsure: i64,
    pub unsure_right: i64,
    pub claude: Json<Agreed>,
    pub events: Json<Agreed>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HoldsWeek {
    pub week: NaiveDate,
    pub let_through: i64,
    pub judged: i64,
    pub right: i64,
}

pub fn weeks_until(now: DateTime<Utc>) -> Vec<NaiveDate> {
    let today = now.date_naive();
    let monday = today - Days::new(u64::from(today.weekday().num_days_from_monday()));
    (0..WEEKS)
        .rev()
        .map(|back| monday - Days::new(7 * back))
        .collect()
}

pub(super) fn start_of(weeks: &[NaiveDate]) -> DateTime<Utc> {
    weeks
        .first()
        .and_then(|week| week.and_hms_opt(0, 0, 0))
        .map_or_else(Utc::now, |start| start.and_utc())
}

impl super::DecisionStore<'_> {
    pub async fn weekly_answers(
        &self,
        weeks: &[NaiveDate],
    ) -> Result<Vec<AnswererWeek>, PersistError> {
        crate::metrics::time_db("decision_weekly_answers", async move {
            Ok(sqlx::query_as(include_str!("sql/weekly.sql"))
                .bind(start_of(weeks))
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn weekly_lesson_holds(
        &self,
        weeks: &[NaiveDate],
    ) -> Result<Vec<HoldsWeek>, PersistError> {
        crate::metrics::time_db("decision_weekly_lesson_holds", async move {
            Ok(sqlx::query_as!(
                HoldsWeek,
                r#"SELECT date_trunc('week', supplied_at)::date AS "week!",
                          count(*) AS "let_through!",
                          count(hold_was_right) FILTER (WHERE writer NOT IN ('jev', 'our_model', 'unknown')) AS "judged!",
                          count(*) FILTER (WHERE hold_was_right AND writer NOT IN ('jev', 'our_model', 'unknown')) AS "right!"
                     FROM decisions.let_through_lessons
                    WHERE supplied_at >= $1 AND stage NOT IN ('step', 'model_need')
                    GROUP BY 1 ORDER BY 1"#,
                start_of(weeks)
            )
            .fetch_all(self.0.pool())
            .await?)
        })
        .await
    }
}

#[cfg(test)]
#[path = "weekly_tests.rs"]
mod tests;
