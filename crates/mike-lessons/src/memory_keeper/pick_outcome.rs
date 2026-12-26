use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::pick::{ABOUT, NONE_KEY, QUESTION, is_about};
use super::supply::SESSION_CURRENT;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::trace::{Delivery, ItemEffect, confirm};
use crate::store::persistence::{PersistError, PersistHandle};

pub const CONSUMER: &str = "thread_card";
const CONFIRMED_DAYS: i64 = 3;
const SENT_CARDS_SQL: &str = "SELECT DISTINCT ON (sent.attempt)
       sent.attempt, sent.supplied_item_id, sent.supplied_at
  FROM (SELECT c.signals -> 0 ->> 'decision_attempt_id' AS attempt, c.supplied_item_id, c.supplied_at
          FROM memory.sent_cards c
         WHERE c.sent_at >= $1 AND jsonb_typeof(c.signals) = 'array') sent
 WHERE sent.attempt IS NOT NULL
 ORDER BY sent.attempt, sent.supplied_at, sent.supplied_item_id";

pub struct Outcome {
    pub decider: Decider,
    pub asked: Asked,
    pub composed: Value,
    pub applied: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Supplied<'a> {
    pub resolution: &'a str,
    pub slug: Option<&'a str>,
    pub sent_a_card: bool,
}

pub fn destination(attempt: Uuid) -> String {
    format!("{CONSUMER}:{attempt}")
}

fn effects(
    supplied: Supplied<'_>,
    attempt: Option<Uuid>,
    applies: bool,
    about: Option<bool>,
) -> Vec<ItemEffect> {
    let action = if supplied.sent_a_card && applies {
        "card"
    } else {
        "none"
    };
    let mut choice = ItemEffect::new(QUESTION, CONSUMER, action);
    choice.effective = Some(json!(supplied.slug.unwrap_or(NONE_KEY)));
    choice.overridden_by = match (applies, supplied.resolution) {
        (false, _) => Some("shadow".to_owned()),
        (true, SESSION_CURRENT) => Some(SESSION_CURRENT.to_owned()),
        (true, _) => None,
    };
    choice.destination = attempt.filter(|_| action == "card").map(destination);
    let mut any = ItemEffect::new(ABOUT, CONSUMER, "none");
    any.effective = about.map(|about| json!(about));
    vec![choice, any]
}

impl Outcome {
    pub fn attempt_id(&self) -> Option<Uuid> {
        self.asked.attempt_id
    }

    pub async fn came_to(self, supplied: Supplied<'_>) {
        let effects = effects(
            supplied,
            self.attempt_id(),
            self.decider.applies(),
            self.asked.noul(ABOUT).map(is_about),
        );
        self.decider
            .mark_items(&self.asked, self.composed, self.applied, &effects)
            .await;
    }
}

pub async fn confirm_sent_cards(persist: &PersistHandle) -> Result<u64, PersistError> {
    let since = Utc::now() - Duration::days(CONFIRMED_DAYS);
    let sent = crate::metrics::time_db("thread_pick_sent_cards", async move {
        sqlx::query_as::<_, (String, i64, DateTime<Utc>)>(SENT_CARDS_SQL)
            .bind(since)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    let deliveries: Vec<Delivery> = sent
        .into_iter()
        .map(|(attempt, item, at)| {
            Delivery::arrived(
                CONSUMER,
                format!("{CONSUMER}:{attempt}"),
                format!("supplied_item:{item}"),
                at,
            )
        })
        .collect();
    confirm(persist, &deliveries).await
}

#[cfg(test)]
#[path = "pick_outcome_tests.rs"]
mod tests;
