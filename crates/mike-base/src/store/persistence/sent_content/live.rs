use std::collections::HashMap;

use sqlx::PgConnection;

use super::derive::{MessageKey, plan_sent_messages, sent_messages_split, whole_sent_envelope};
use super::store::{
    SentRow, insert_sent_messages, sent_message_ids, set_sent_envelopes, set_sent_message_counts,
};
use crate::store::persistence::PersistError;
use crate::store::persistence::messages::{CanonicalMessage, canonical_clean_messages};

pub struct CapturedBodies<'a> {
    pub original: &'a [u8],
    pub sent: &'a [u8],
}

pub struct OriginalMessages<'a> {
    pub canonical: &'a [CanonicalMessage],
    pub ids: &'a HashMap<String, i64>,
    pub predecessor_request_id: Option<i64>,
}

#[derive(Debug, Default)]
pub struct SentPlan {
    pub envelope: Option<Vec<u8>>,
    pub count: Option<i32>,
    rows: Vec<CanonicalMessage>,
}

pub fn plan_captured_sent(
    request_id: i64,
    bodies: CapturedBodies<'_>,
    canonical: &[CanonicalMessage],
) -> SentPlan {
    if bodies.original == bodies.sent || !sent_messages_split(bodies.sent) {
        return SentPlan::default();
    }
    let sent = match canonical_clean_messages(bodies.sent) {
        Ok(sent) => sent,
        Err(error) => {
            tracing::warn!(
                request_id,
                error = %error,
                "sent messages could not be canonicalised; storing the whole sent body as its envelope"
            );
            return SentPlan {
                envelope: Some(whole_sent_envelope(bodies.original, bodies.sent)),
                ..SentPlan::default()
            };
        }
    };
    let keys: Vec<MessageKey<'_>> = canonical.iter().map(MessageKey::from).collect();
    let plan = plan_sent_messages(&keys, sent);
    SentPlan {
        envelope: None,
        count: plan.count,
        rows: plan.rows,
    }
}

pub async fn write_planned_sent_messages(
    conn: &mut PgConnection,
    request_id: i64,
    plan: &SentPlan,
    original: OriginalMessages<'_>,
) -> Result<(), PersistError> {
    if plan.rows.is_empty() {
        return Ok(());
    }
    let mut known = original.ids.clone();
    let unresolved = plan.rows.iter().any(|m| !known.contains_key(&m.sha));
    if unresolved && let Some(predecessor) = original.predecessor_request_id {
        known.extend(sent_message_ids(conn, &[predecessor]).await?);
    }
    let rows: Vec<SentRow<'_>> = plan
        .rows
        .iter()
        .map(|message| SentRow {
            request_id,
            message,
        })
        .collect();
    insert_sent_messages(conn, &rows, &known).await
}

pub async fn stamp_sent_plan_columns(
    conn: &mut PgConnection,
    request_id: i64,
    plan: &SentPlan,
) -> Result<(), PersistError> {
    if let Some(envelope) = &plan.envelope {
        return set_sent_envelopes(conn, &[request_id], std::slice::from_ref(envelope)).await;
    }
    if let Some(count) = plan.count {
        set_sent_message_counts(conn, &[request_id], &[count]).await?;
    }
    Ok(())
}

pub async fn write_captured_sent_messages(
    conn: &mut PgConnection,
    request_id: i64,
    bodies: CapturedBodies<'_>,
    original: OriginalMessages<'_>,
) -> Result<(), PersistError> {
    let plan = plan_captured_sent(request_id, bodies, original.canonical);
    if let Some(envelope) = &plan.envelope {
        return set_sent_envelopes(conn, &[request_id], std::slice::from_ref(envelope)).await;
    }
    if let Some(count) = plan.count {
        set_sent_message_counts(conn, &[request_id], &[count]).await?;
    }
    write_planned_sent_messages(conn, request_id, &plan, original).await
}
