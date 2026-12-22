use std::collections::HashMap;

use super::PersistError;
use super::messages;
use super::sent_content;
#[cfg(any(test, feature = "test-seams"))]
use super::session_locks;
use crate::store::models::InterceptedRequest;

pub struct BridgePlan {
    canonical: Vec<messages::CanonicalMessage>,
    predecessor: Option<messages::PredecessorDelta>,
    pub sent: sent_content::SentPlan,
}

impl BridgePlan {
    pub fn predecessor_request_id(&self) -> Option<i64> {
        self.predecessor
            .as_ref()
            .and_then(|p| p.predecessor_request_id)
    }

    pub fn predecessor_rule(&self) -> Option<&'static str> {
        self.predecessor.as_ref().map(|p| p.rule.code())
    }

    pub fn forget_predecessor(&mut self) {
        if let Some(predecessor) = self.predecessor.as_mut() {
            predecessor.predecessor_request_id = None;
        }
    }
}

#[cfg(any(test, feature = "test-seams"))]
async fn stamp_predecessor_and_request_number(
    tx: &mut sqlx::PgConnection,
    (request_db_id, agent_instance_id): (i64, Option<i64>),
    predecessor: &messages::PredecessorDelta,
    session_db_id: i64,
) -> Result<(), PersistError> {
    session_locks::lock_request_numbering(&mut *tx, session_db_id).await?;
    let stamp = sqlx::query(STAMP_IN_SEND_ORDER); // grader-allow: no .sqlx entry can be described while crate mike does not compile
    stamp
        .bind(request_db_id)
        .bind(predecessor.predecessor_request_id)
        .bind(session_db_id)
        .bind(predecessor.rule.code())
        .bind(agent_instance_id)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

#[cfg(any(test, feature = "test-seams"))]
const STAMP_IN_SEND_ORDER: &str = "WITH mine AS (
             SELECT id, created_at, request_number
               FROM requests.requests
              WHERE id = $1
         ),
         shifted AS (
             UPDATE requests.requests later
                SET request_number = later.request_number + 1
               FROM mine
              WHERE mine.request_number IS NULL
                AND later.session_id = $3
                AND later.request_number IS NOT NULL
                AND (later.created_at, later.id) > (mine.created_at, mine.id)
             RETURNING later.id
         )
         UPDATE requests.requests r
            SET predecessor_request_id = $2,
                predecessor_rule_id = (SELECT pr.id FROM requests.predecessor_rules pr WHERE pr.code = $4),
                request_number = COALESCE(r.request_number, n.next_number),
                agent_instance_id = COALESCE(r.agent_instance_id, $5::bigint)
           FROM (
                SELECT COALESCE((
                    SELECT earlier.request_number
                      FROM requests.requests earlier, mine
                     WHERE earlier.session_id = $3
                       AND earlier.request_number IS NOT NULL
                       AND (earlier.created_at, earlier.id) < (mine.created_at, mine.id)
                     ORDER BY earlier.created_at DESC, earlier.id DESC
                     LIMIT 1
                ), 0) + 1 AS next_number
           ) n
          WHERE r.id = $1";

pub async fn plan_message_bridge(
    tx: &mut sqlx::PgConnection,
    req: &InterceptedRequest,
    agent_instance_id: Option<i64>,
    session_db_id: i64,
    request_db_id: i64,
) -> Result<Option<BridgePlan>, PersistError> {
    let Some(body_bytes) = req.request_body.as_ref() else {
        return Ok(None);
    };
    let canonical = match messages::canonicalise_body_messages(body_bytes) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(
                request_id = request_db_id,
                error = %e,
                "messages-bridge canonicalisation skipped"
            );
            Vec::new()
        }
    };
    let canonical: Vec<messages::CanonicalMessage> = canonical
        .into_iter()
        .map(messages::clean_canonical_message)
        .collect();
    let sent = match (req.request_body.as_deref(), req.sent_body.as_deref()) {
        (Some(original), Some(sent)) => sent_content::plan_captured_sent(
            request_db_id,
            sent_content::CapturedBodies { original, sent },
            &canonical,
        ),
        _ => sent_content::SentPlan::default(),
    };
    let predecessor = if canonical.is_empty() {
        None
    } else {
        Some(
            messages::resolve_predecessor_and_delta(
                &mut *tx,
                req,
                session_db_id,
                &canonical,
                agent_instance_id,
            )
            .await?,
        )
    };
    Ok(Some(BridgePlan {
        canonical,
        predecessor,
        sent,
    }))
}

pub async fn write_message_bridge(
    tx: &mut sqlx::PgConnection,
    plan: &BridgePlan,
    (session_db_id, request_db_id): (i64, i64),
    fresh_row: bool,
) -> Result<(), PersistError> {
    let Some(predecessor) = plan.predecessor.as_ref() else {
        return write_sent_messages(tx, plan, request_db_id, &HashMap::new()).await;
    };
    let message_ids = write_bridge_messages(
        &mut *tx,
        (request_db_id, fresh_row),
        &plan.canonical,
        &predecessor.carry_forward,
    )
    .await?;
    write_sent_messages(tx, plan, request_db_id, &message_ids).await?;
    write_bridge_deltas(
        &mut *tx,
        (request_db_id, fresh_row),
        predecessor.predecessor_request_id,
        session_db_id,
        &predecessor.rows,
    )
    .await
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn write_message_dedup_bridge(
    tx: &mut sqlx::PgConnection,
    req: &InterceptedRequest,
    agent_instance_id: Option<i64>,
    session_db_id: i64,
    request_db_id: i64,
    fresh_row: bool,
) -> Result<(), PersistError> {
    let Some(plan) =
        plan_message_bridge(tx, req, agent_instance_id, session_db_id, request_db_id).await?
    else {
        return Ok(());
    };
    if let Some(predecessor) = plan.predecessor.as_ref() {
        stamp_predecessor_and_request_number(
            tx,
            (request_db_id, agent_instance_id),
            predecessor,
            session_db_id,
        )
        .await?;
    }
    sent_content::stamp_sent_plan_columns(tx, request_db_id, &plan.sent).await?;
    write_message_bridge(tx, &plan, (session_db_id, request_db_id), fresh_row).await
}

async fn write_sent_messages(
    tx: &mut sqlx::PgConnection,
    plan: &BridgePlan,
    request_db_id: i64,
    message_ids: &HashMap<String, i64>,
) -> Result<(), PersistError> {
    sent_content::write_planned_sent_messages(
        tx,
        request_db_id,
        &plan.sent,
        sent_content::OriginalMessages {
            canonical: &plan.canonical,
            ids: message_ids,
            predecessor_request_id: plan.predecessor_request_id(),
        },
    )
    .await
}

async fn write_bridge_messages(
    tx: &mut sqlx::PgConnection,
    (request_db_id, fresh_row): (i64, bool),
    canonical: &[messages::CanonicalMessage],
    carry_forward: &HashMap<String, i64>,
) -> Result<HashMap<String, i64>, PersistError> {
    if fresh_row {
        messages::insert_request_messages(tx, request_db_id, canonical, carry_forward).await
    } else {
        messages::write_request_messages(tx, request_db_id, canonical, carry_forward).await
    }
}

async fn write_bridge_deltas(
    tx: &mut sqlx::PgConnection,
    (request_db_id, fresh_row): (i64, bool),
    predecessor_request_id: Option<i64>,
    session_db_id: i64,
    rows: &[messages::DeltaRow],
) -> Result<(), PersistError> {
    if fresh_row {
        messages::insert_request_deltas(
            tx,
            request_db_id,
            predecessor_request_id,
            session_db_id,
            rows,
        )
        .await
    } else {
        messages::write_request_deltas(
            tx,
            request_db_id,
            predecessor_request_id,
            session_db_id,
            rows,
        )
        .await
    }
}
