use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::application::EffectRow;
use super::entry::Entry;
use super::writer::{Gap, GapKey};
use crate::store::persistence::{PersistError, PersistHandle};

pub async fn write_entries(
    persist: &PersistHandle,
    entries: &[Entry],
) -> Result<u64, PersistError> {
    let given = json!(entries);
    crate::metrics::time_db("decision_capture_attempts", async move {
        let mut tx = persist.pool().begin().await?;
        sqlx::query(include_str!("sql/opportunity.sql"))
            .bind(&given)
            .execute(&mut *tx)
            .await?;
        sqlx::query(include_str!("sql/snapshot.sql"))
            .bind(&given)
            .execute(&mut *tx)
            .await?;
        sqlx::query(include_str!("sql/items.sql"))
            .bind(&given)
            .execute(&mut *tx)
            .await?;
        let added = sqlx::query(include_str!("sql/attempt.sql"))
            .bind(&given)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        sqlx::query(include_str!("sql/answers.sql"))
            .bind(&given)
            .execute(&mut *tx)
            .await?;
        sqlx::query(include_str!("sql/withhold.sql"))
            .bind(&given)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(added)
    })
    .await
}

pub async fn withdraw_texts(persist: &PersistHandle) -> Result<i64, PersistError> {
    crate::metrics::time_db("decision_withdraw_texts", async move {
        Ok(sqlx::query_scalar("SELECT decisions.withdraw_texts()")
            .fetch_one(persist.pool())
            .await?)
    })
    .await
}

pub async fn write_effects(
    persist: &PersistHandle,
    rows: &[EffectRow],
) -> Result<i64, PersistError> {
    let given = json!(rows);
    crate::metrics::time_db("decision_capture_effects", async move {
        sqlx::query(include_str!("sql/effects.sql"))
            .bind(&given)
            .execute(persist.pool())
            .await?;
        Ok(
            sqlx::query_scalar(include_str!("sql/effects_without_question.sql"))
                .bind(&given)
                .fetch_one(persist.pool())
                .await?,
        )
    })
    .await
}

pub async fn write_passed_over(
    persist: &PersistHandle,
    (point, reason): (&str, &str),
    times: i64,
) -> Result<(), PersistError> {
    let machine = persist.host_machine().unwrap_or_default();
    crate::metrics::time_db("decision_passed_over", async move {
        sqlx::query(
            "INSERT INTO decisions.passed_over (day, machine_uuid, point, reason, times)
             VALUES ((now() AT TIME ZONE 'UTC')::date, $1, $2, $3, $4)
             ON CONFLICT (day, machine_uuid, point, reason)
             DO UPDATE SET times = passed_over.times + excluded.times",
        )
        .bind(machine)
        .bind(point)
        .bind(reason)
        .bind(times)
        .execute(persist.pool())
        .await?;
        Ok(())
    })
    .await
}

pub async fn write_gaps(
    persist: &PersistHandle,
    gaps: &BTreeMap<GapKey, Gap>,
) -> Result<(), PersistError> {
    let rows: Vec<Value> = gaps
        .iter()
        .map(|((point, what, why), gap)| {
            json!({
                "point": point, "what": what, "why": why, "lost": gap.lost,
                "first_at": gap.first_at, "last_at": gap.last_at,
            })
        })
        .collect();
    crate::metrics::time_db("decision_capture_gaps", async move {
        sqlx::query(
            "INSERT INTO decisions.capture_gaps
                    (machine_uuid, point, what, why, lost, first_at, last_at)
             SELECT $1, g.point, g.what, g.why, g.lost, g.first_at, g.last_at
               FROM jsonb_to_recordset($2) AS g(
                    point text, what text, why text, lost bigint, first_at timestamptz,
                    last_at timestamptz)",
        )
        .bind(persist.host_machine())
        .bind(json!(rows))
        .execute(persist.pool())
        .await?;
        Ok(())
    })
    .await
}
