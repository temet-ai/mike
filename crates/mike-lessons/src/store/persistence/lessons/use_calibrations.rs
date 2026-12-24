use chrono::{DateTime, Utc};

use crate::lesson_cache::{UseCalibration, UseWeights};
use crate::lesson_use::Refit;
use crate::lesson_use::history::JudgedSupply;
use crate::store::persistence::PersistError;

fn rows(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn judged_lesson_supplies(self) -> Result<Vec<JudgedSupply>, PersistError> {
        crate::metrics::time_db("judged_lesson_supplies", async move {
            Ok(sqlx::query_file_as!(
                JudgedSupply,
                "src/store/persistence/lessons/judged_supplies.sql"
            )
            .fetch_all(self.pool())
            .await?)
        })
        .await
    }

    pub async fn newest_use_fit_at(self) -> Result<Option<DateTime<Utc>>, PersistError> {
        Ok(sqlx::query_scalar!(
            "SELECT fitted_at FROM memory.lesson_use_calibrations ORDER BY id DESC LIMIT 1"
        )
        .fetch_optional(self.pool())
        .await?)
    }

    pub async fn adopted_use_calibration(self) -> Result<Option<UseCalibration>, PersistError> {
        let row = sqlx::query!(
            "SELECT id, weights, floor FROM memory.lesson_use_calibrations
              WHERE adopted ORDER BY id DESC LIMIT 1"
        )
        .fetch_optional(self.pool())
        .await?;
        row.map(|row| {
            Ok(UseCalibration {
                id: Some(row.id),
                weights: serde_json::from_value::<UseWeights>(row.weights)?,
                floor: row.floor,
            })
        })
        .transpose()
    }

    pub async fn record_use_fit(self, refit: &Refit) -> Result<i64, PersistError> {
        let id = sqlx::query_scalar!(
            "INSERT INTO memory.lesson_use_calibrations
                    (adopted, weights, floor, train_rows, held_out_rows, held_out_log_loss,
                     in_force_log_loss, bands, at_floor)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
             RETURNING id",
            refit.adopted,
            serde_json::to_value(refit.weights)?,
            refit.floor,
            rows(refit.train_rows),
            rows(refit.held_out_rows),
            refit.held_out_log_loss,
            refit.in_force_log_loss,
            serde_json::to_value(&refit.bands)?,
            serde_json::to_value(refit.at_floor)?,
        )
        .fetch_one(self.pool())
        .await?;
        Ok(id)
    }
}

#[cfg(test)]
#[path = "use_calibrations_tests.rs"]
mod use_calibrations_tests;
