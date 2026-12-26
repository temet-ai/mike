use chrono::{DateTime, Utc};
use serde_json::Value;

use super::selection::{TakenBackBy, cannot_run, take_back, tell_every_machine};
use crate::lesson_use::in_time::MachineTimes;
use crate::store::persistence::PersistError;
use crate::store::persistence::lesson_fits::GATES;

const FIT_TIMES: &str = include_str!("fit_times.sql");
const WAITS: &str = "UPDATE memory.lesson_selection_fits SET waits_for = $2
                      WHERE id = $1 AND decision = 'candidate' AND taken_back_at IS NULL
                        AND waits_for IS DISTINCT FROM $2";
const PUT_IN_FORCE: &str = "UPDATE memory.lesson_selection_fits
                               SET decision = 'activated', confirmed_at = now(), waits_for = NULL,
                                   reason = concat(reason, '. ', $2::text),
                                   report = report || jsonb_build_object('trial', $3::jsonb)
                             WHERE id = $1 AND decision = 'candidate' AND taken_back_at IS NULL
                               AND gates = $4";

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn fit_times(
        self,
        fit_id: i64,
        (since, now): (DateTime<Utc>, DateTime<Utc>),
    ) -> Result<Vec<MachineTimes>, PersistError> {
        crate::metrics::time_db("lesson_fit_times", async move {
            Ok(sqlx::query_as(FIT_TIMES)
                .bind(fit_id)
                .bind(since)
                .bind(now)
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }

    pub async fn keep_on_trial(self, fit_id: i64, waits_for: &str) -> Result<(), PersistError> {
        sqlx::query(WAITS)
            .bind(fit_id)
            .bind(waits_for)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub async fn put_in_force(
        self,
        fit_id: i64,
        (how, trial): (&str, &Value),
    ) -> Result<bool, PersistError> {
        let mut tx = self.pool().begin().await?;
        let done = sqlx::query(PUT_IN_FORCE)
            .bind(fit_id)
            .bind(how)
            .bind(trial)
            .bind(GATES)
            .execute(&mut *tx)
            .await?;
        let out = cannot_run(&mut tx).await?;
        take_back(&mut tx, &out, TakenBackBy::Mike).await?;
        tell_every_machine(&mut tx).await?;
        tx.commit().await?;
        let is_out = out.iter().any(|one| one.fit_id == fit_id);
        Ok(done.rows_affected() == 1 && !is_out)
    }
}

#[cfg(test)]
#[path = "fit_trials_tests.rs"]
mod tests;
