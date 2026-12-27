use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};

use super::stated_examples;
use super::tag_decide::{CONSUMER, POINT, destination, item_key, question_key};
use crate::llm::decisions::learning::axis_of;
use crate::llm::decisions::trace::{Delivery, Observation, Seen, confirm, observe};
use crate::store::persistence::{PersistError, PersistHandle};

const ANSWERS_SQL: &str = "SELECT id, right(COALESCE(final_assistant_text, ''), 2000)
  FROM memory.operator_turns WHERE id = ANY($1)";
const NAMED_GROUPS_SQL: &str =
    "SELECT c.id AS group_id, c.named_pattern AS pattern, c.decided_at, m.item_id
  FROM memory.pattern_candidates c
 CROSS JOIN LATERAL unnest(c.member_item_ids) AS m(item_id)
 WHERE c.status = 'named' AND c.named_pattern IS NOT NULL AND c.decided_at >= $1";
const STORED_SQL: &str = "SELECT id, correction_item_id, assigned_at
  FROM memory.pattern_assignments WHERE assigned_at >= $1";
const HISTORY_DAYS: i64 = 180;
const CONFIRMED_DAYS: i64 = 3;
const GROUP_NAMED: &str = "pattern_group_named";

pub async fn corrected_answers(
    persist: &PersistHandle,
    turns: &[i64],
) -> Result<HashMap<i64, String>, PersistError> {
    let rows = crate::metrics::time_db("corrected_answers", async move {
        sqlx::query_as::<_, (i64, String)>(ANSWERS_SQL)
            .bind(turns)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    Ok(rows.into_iter().collect())
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct NamedMember {
    pub group_id: i64,
    pub pattern: String,
    pub decided_at: DateTime<Utc>,
    pub item_id: i64,
}

pub fn observation(member: &NamedMember) -> Observation {
    Observation {
        point: POINT.to_owned(),
        axis: axis_of(&question_key(member.item_id)),
        item_key: item_key(member.item_id),
        state: Seen::Settled,
        value: Some(member.pattern.clone()),
        writer: "unknown",
        source: GROUP_NAMED,
        source_version: 1,
        source_key: format!("pattern_candidate:{}", member.group_id),
        assisted: true,
        partial: true,
        observed_at: member.decided_at,
        available_at: member.decided_at,
        detail: serde_json::json!({ "group": member.group_id }),
        withdrawn: false,
    }
}

async fn confirm_stored_tags(
    persist: &PersistHandle,
    now: DateTime<Utc>,
) -> Result<u64, PersistError> {
    let since = now - Duration::days(CONFIRMED_DAYS);
    let stored = crate::metrics::time_db("pattern_assignments_stored", async move {
        sqlx::query_as::<_, (i64, i64, DateTime<Utc>)>(STORED_SQL)
            .bind(since)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    let deliveries: Vec<Delivery> = stored
        .into_iter()
        .map(|(id, item, at)| {
            Delivery::arrived(CONSUMER, destination(item), format!("assignment:{id}"), at)
        })
        .collect();
    confirm(persist, &deliveries).await
}

async fn note_named_groups(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<i64, PersistError> {
    let members = crate::metrics::time_db("pattern_groups_named", async move {
        sqlx::query_as::<_, NamedMember>(NAMED_GROUPS_SQL)
            .bind(since)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    let observations: Vec<Observation> = members.iter().map(observation).collect();
    observe(persist, &observations).await
}

pub async fn sync_semantic_tag_evidence(persist: &PersistHandle) -> Result<(), PersistError> {
    let now = Utc::now();
    confirm_stored_tags(persist, now).await?;
    let since = now - Duration::days(HISTORY_DAYS);
    note_named_groups(persist, since).await?;
    stated_examples::sync(persist, since).await?;
    Ok(())
}

#[cfg(test)]
#[path = "pattern_examples_tests.rs"]
mod tests;
