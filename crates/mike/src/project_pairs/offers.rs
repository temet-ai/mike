use std::time::Duration;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::api::handlers::project_merge_suggest::{CONSUMER, Suggestion};
use crate::llm::decisions::trace::{Delivery, confirm, settled_within};
use crate::store::persistence::{PersistError, PersistHandle};

pub(crate) const UNKNOWN: &str = "unknown";
pub(crate) const NOT_SHOWN: &str = "not_shown";
const EFFECTS_ARE_WRITTEN: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Offer {
    pub(crate) suggestion: Suggestion,
    pub(crate) pair_key: String,
    pub(crate) version: String,
    pub(crate) attempt_id: Option<Uuid>,
}

pub(crate) async fn keep(persist: &PersistHandle, offers: &[Offer]) -> Result<(), PersistError> {
    if offers.is_empty() {
        return Ok(());
    }
    let pairs: Vec<&str> = offers.iter().map(|o| o.pair_key.as_str()).collect();
    let versions: Vec<&str> = offers.iter().map(|o| o.version.as_str()).collect();
    let attempts: Vec<Option<Uuid>> = offers.iter().map(|o| o.attempt_id).collect();
    crate::metrics::time_db("project_pair_offers", async {
        sqlx::query(
            "INSERT INTO projects.pair_offers (pair_key, version, attempt_id)
             SELECT * FROM unnest($1::text[], $2::text[], $3::uuid[])
             ON CONFLICT ON CONSTRAINT pair_offers_once DO NOTHING",
        )
        .bind(pairs)
        .bind(versions)
        .bind(attempts)
        .execute(persist.pool())
        .await?;
        Ok(())
    })
    .await
}

pub(crate) async fn mikes_answer(
    persist: &PersistHandle,
    pair_key: &str,
) -> Result<String, PersistError> {
    crate::metrics::time_db("project_pair_shown", async {
        Ok(sqlx::query_scalar(include_str!("mikes_answer.sql"))
            .bind(pair_key)
            .fetch_one(persist.pool())
            .await?)
    })
    .await
}

pub(crate) async fn confirm_offered(persist: &PersistHandle) -> Result<u64, PersistError> {
    settled_within(persist, EFFECTS_ARE_WRITTEN).await;
    let offered: Vec<(i64, Uuid, DateTime<Utc>)> =
        crate::metrics::time_db("project_pair_offers_to_confirm", async {
            Ok::<_, PersistError>(
                sqlx::query_as(include_str!("offers_to_confirm.sql"))
                    .bind(CONSUMER)
                    .fetch_all(persist.pool())
                    .await?,
            )
        })
        .await?;
    let arrived: Vec<Delivery> = offered
        .into_iter()
        .map(|(id, attempt, at)| {
            Delivery::arrived(
                CONSUMER,
                attempt.to_string(),
                format!("pair_offer:{id}"),
                at,
            )
        })
        .collect();
    confirm(persist, &arrived).await
}
