use crate::store::persistence::launch_repo::LaunchPersist as _;
use std::collections::{HashMap, HashSet};
use std::future::{Future, ready};
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Serialize;
use tokio::sync::oneshot;
use tokio::time::Instant;
use uuid::Uuid;

use crate::base_state::BaseState;
use crate::launch::brief_delivery::brief_reminder;
use crate::store::models::{ReminderSource, SystemReminder};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::mailbox::MailboxMessageRow;
use crate::store::persistence::workspace::QueuedLaunchBrief;
use crate::web_base::client_serves::by_deadline;

const MAIL_CLAIM_BUDGET: Duration = Duration::from_millis(600);
const RECORDED_MAIL_LIMIT: i64 = 16;

#[derive(Debug, Serialize)]
pub struct MailBlock {
    pub source: &'static str,
    pub message_id: Option<Uuid>,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct MailClaimResponse {
    pub blocks: Vec<MailBlock>,
}

#[derive(Clone)]
struct ClaimJob {
    state: BaseState,
    persist: PersistHandle,
    session: Uuid,
    source: &'static str,
}

pub async fn post_mail_claim(
    State(state): State<BaseState>,
    Path(id): Path<String>,
) -> Result<Json<MailClaimResponse>, StatusCode> {
    post_mail_claim_within(state, id, MAIL_CLAIM_BUDGET).await
}

pub async fn post_mail_claim_within(
    state: BaseState,
    id: String,
    budget: Duration,
) -> Result<Json<MailClaimResponse>, StatusCode> {
    let Ok(session) = Uuid::parse_str(&id) else {
        return Err(StatusCode::BAD_REQUEST);
    };
    crate::web_base::client_serves::require_client_serves(&state, "client_serves_mail")?;
    let Some(persist) = state.persist().cloned() else {
        return Ok(Json(MailClaimResponse { blocks: Vec::new() }));
    };
    crate::client_stages::declare_from_client(&state, &id, [crate::client_stages::MAIL]);
    let deadline = Instant::now() + budget;
    let (briefs, recorded) = tokio::join!(
        by_deadline(deadline, pending_briefs(persist.clone(), session)),
        by_deadline(deadline, recorded_mail(persist.clone(), session)),
    );
    let briefs = briefs.unwrap_or_default();
    let job = ClaimJob {
        state: state.clone(),
        persist: persist.clone(),
        session,
        source: "mailbox",
    };
    let mut waiting: Vec<(Uuid, SystemReminder)> = split_queue(&state, &id).await;
    let mut seen: HashSet<Uuid> = waiting.iter().map(|(message, _)| *message).collect();
    for (message_uuid, brief) in &briefs {
        if seen.insert(*message_uuid) {
            waiting.push((*message_uuid, brief_reminder(session, brief)));
        }
    }
    let mut written_order = HashMap::new();
    for (place, row) in recorded.unwrap_or_default().into_iter().enumerate() {
        written_order.insert(row.message_uuid, place);
        if seen.insert(row.message_uuid) {
            waiting.push((row.message_uuid, row.to_reminder()));
        }
    }
    waiting.sort_by_key(|(message_uuid, _)| {
        let place = written_order.get(message_uuid).copied();
        (
            !briefs.contains_key(message_uuid),
            place.unwrap_or(usize::MAX),
        )
    });
    let mut replies = Vec::new();
    for (message_uuid, reminder) in waiting {
        let source = if briefs.contains_key(&message_uuid) {
            "launch_brief"
        } else {
            "mailbox"
        };
        replies.push(spawn_claim(
            ClaimJob {
                source,
                ..job.clone()
            },
            ready(reminder),
        ));
    }
    let mut blocks = Vec::new();
    for reply in replies {
        blocks.extend(collect(reply, deadline).await);
    }
    Ok(Json(MailClaimResponse { blocks }))
}

async fn recorded_mail(persist: PersistHandle, session: Uuid) -> Vec<MailboxMessageRow> {
    if crate::mcp_channel::listeners().is_live(session) {
        return Vec::new();
    }
    match persist
        .launch()
        .fetch_mail_for_drain(session, RECORDED_MAIL_LIMIT)
        .await
    {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(session_id = %session, error = %e, "mail claim: reading the mail waiting in the database failed");
            Vec::new()
        }
    }
}

async fn pending_briefs(persist: PersistHandle, session: Uuid) -> HashMap<Uuid, QueuedLaunchBrief> {
    match persist.claimable_launch_briefs(session).await {
        Ok(briefs) => briefs.into_iter().map(|b| (b.message_uuid, b)).collect(),
        Err(e) => {
            tracing::warn!(session_id = %session, error = %e, "mail claim: reading launch briefs failed");
            HashMap::new()
        }
    }
}

async fn split_queue(state: &BaseState, id: &str) -> Vec<(Uuid, SystemReminder)> {
    let mut store = state.store.write().await;
    let claimed = store.claim_reminders(id);
    let mut mailbox = Vec::new();
    let mut rest = Vec::new();
    for reminder in claimed {
        match reminder.source {
            ReminderSource::SessionMailbox { message_uuid, .. } => {
                mailbox.push((message_uuid, reminder));
            }
            _ => rest.push(reminder),
        }
    }
    for reminder in rest.into_iter().rev() {
        store.requeue_reminder(id, reminder);
    }
    mailbox
}

async fn collect(mut reply: oneshot::Receiver<MailBlock>, deadline: Instant) -> Option<MailBlock> {
    match tokio::time::timeout_at(deadline, &mut reply).await {
        Ok(block) => block.ok(),
        Err(_) => {
            reply.close();
            reply.try_recv().ok()
        }
    }
}

fn spawn_claim(
    job: ClaimJob,
    reminder: impl Future<Output = SystemReminder> + Send + 'static,
) -> oneshot::Receiver<MailBlock> {
    let (reply, receiver) = oneshot::channel();
    tokio::spawn(async move {
        let reminder = reminder.await;
        let ReminderSource::SessionMailbox { message_uuid, .. } = reminder.source else {
            return;
        };
        let Some(block) = claim_block(&job, message_uuid, &reminder).await else {
            return;
        };
        if reply.send(block).is_ok() {
            stamp_sent(&job, message_uuid).await;
        } else {
            release_late_claim(&job, message_uuid, reminder).await;
        }
    });
    receiver
}

async fn claim_block(
    job: &ClaimJob,
    message_uuid: Uuid,
    reminder: &SystemReminder,
) -> Option<MailBlock> {
    let id = job.session.to_string();
    match job.persist.launch().claim_message(message_uuid).await {
        Ok(true) => Some(MailBlock {
            source: job.source,
            message_id: Some(message_uuid),
            text: unwrapped(&reminder.payload).to_owned(),
        }),
        Ok(false) => None,
        Err(e) => {
            tracing::warn!(session_id = %id, %message_uuid, error = %e, "mail claim failed — requeueing");
            job.state
                .store
                .write()
                .await
                .requeue_reminder(&id, reminder.clone());
            None
        }
    }
}

fn unwrapped(payload: &str) -> &str {
    crate::wire::system_reminder::whole(payload)
        .and_then(|block| block.body.strip_prefix('\n'))
        .and_then(|body| body.strip_suffix('\n'))
        .unwrap_or(payload)
}

async fn stamp_sent(job: &ClaimJob, message_uuid: Uuid) {
    if let Err(e) = job
        .persist
        .launch()
        .consume_client_claimed(message_uuid)
        .await
    {
        tracing::warn!(session_id = %job.session, %message_uuid, error = %e, "mail claim: recording the message consumed by the client failed");
    }
}

async fn release_late_claim(job: &ClaimJob, message_uuid: Uuid, reminder: SystemReminder) {
    tracing::info!(session_id = %job.session, %message_uuid, "mail claim: answered before this message was claimed — released for the next claim");
    unclaim(job, message_uuid).await;
    job.state
        .store
        .write()
        .await
        .requeue_reminder(&job.session.to_string(), reminder);
}

async fn unclaim(job: &ClaimJob, message_uuid: Uuid) {
    if let Err(e) = job.persist.launch().unclaim_message(message_uuid).await {
        tracing::warn!(session_id = %job.session, %message_uuid, error = %e, "mail claim: releasing a late claim failed");
    }
}
