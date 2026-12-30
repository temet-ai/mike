use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::lesson_use::evidence::Basis;
use crate::lesson_use::ledger::LessonRecord;
use crate::store::persistence::PersistError;

const REPLACE_RECORDS: &str = include_str!("replace_receipt_records.sql");
const HISTORY_STANDS: &str = "SELECT coalesce((
           SELECT NOT memory.lesson_receipts_see_excluded(b.known_at, b.exclusions_known)
             FROM memory.lesson_receipt_basis b), false)";
const FIRST_WORDS: i32 = 1;

fn record_row(lesson: &LessonRecord, reworded: &HashMap<i64, i32>) -> Value {
    let revision = reworded.get(&lesson.lesson_id).copied();
    let (record, situation) = (lesson.record, &lesson.situation);
    json!({
        "lesson_id": lesson.lesson_id,
        "judged": record.judged,
        "applicable": record.applicable,
        "told": record.told,
        "used": record.used,
        "applied_mean": situation.applied_mean,
        "applied_n": situation.applied_n,
        "beside_mean": situation.beside_mean,
        "beside_n": situation.beside_n,
        "lesson_revision": revision.unwrap_or(FIRST_WORDS),
    })
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn replace_lesson_receipt_records(
        self,
        records: &[LessonRecord],
        known_at: DateTime<Utc>,
        model: &str,
        basis: &Basis,
    ) -> Result<u64, PersistError> {
        let reworded: HashMap<i64, i32> = basis.reworded.iter().copied().collect();
        let rows: Vec<Value> = records
            .iter()
            .map(|lesson| record_row(lesson, &reworded))
            .collect();
        crate::metrics::time_db("replace_lesson_receipt_records", async move {
            let done = sqlx::query(REPLACE_RECORDS)
                .bind(Value::Array(rows))
                .bind(known_at)
                .bind(model)
                .bind(&basis.exclusions)
                .execute(self.pool())
                .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn lesson_history_stands(self) -> Result<bool, PersistError> {
        crate::metrics::time_db("lesson_history_stands", async move {
            Ok(sqlx::query_scalar(HISTORY_STANDS)
                .fetch_one(self.pool())
                .await?)
        })
        .await
    }
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod selection_tests;

#[cfg(test)]
#[path = "selection_exclusion_tests.rs"]
mod selection_exclusion_tests;

#[cfg(test)]
#[path = "selection_readings_tests.rs"]
mod selection_readings_tests;
