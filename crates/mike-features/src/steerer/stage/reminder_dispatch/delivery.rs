use super::requeue_reminder;
use crate::injection::Refusal;
use crate::reminders::appender::payload_present_in_last_user_message;
use crate::reminders::inject::{InjectBookkeeping, inject_system_reminder};
use crate::state::AppState;
use crate::store::models::{ReminderSource, SystemReminder};
use crate::store::persistence::PersistError;
use crate::store::persistence::launch_repo::LaunchPersist as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Injected,
    AlreadyInMessage,
    GateSuppressed(&'static str),
    Requeued,
    Unspliceable,
}

pub async fn inject_or_requeue(
    state: &AppState,
    session_id: &str,
    reminder: SystemReminder,
    requeue_for_future_redelivery: bool,
    bk: &mut InjectBookkeeping<'_>,
    injected_list: &mut Vec<SystemReminder>,
) -> Delivery {
    let in_message = payload_present_in_last_user_message(bk.post_filter_body, &reminder.payload);
    let attached = if in_message {
        Ok(Delivery::AlreadyInMessage)
    } else {
        inject_system_reminder(session_id, &reminder, bk).map(|()| Delivery::Injected)
    };
    let delivery = match attached {
        Ok(delivery) => {
            record_injected(
                state,
                session_id,
                requeue_for_future_redelivery,
                reminder,
                injected_list,
            )
            .await;
            return delivery;
        }
        Err(Refusal::Suppressed(reason)) => {
            log_gate_dropped(session_id, &reminder, reason);
            return Delivery::GateSuppressed(reason);
        }
        Err(Refusal::NoUserTurn) => Delivery::Requeued,
        Err(Refusal::Unspliceable) => Delivery::Unspliceable,
    };

    log_inject_failed(session_id, &reminder);
    unclaim_mailbox_message_after_failed_inject(state, session_id, &reminder).await;
    requeue_reminder(state, session_id, reminder).await;
    delivery
}

async fn record_injected(
    state: &AppState,
    session_id: &str,
    requeue_for_future_redelivery: bool,
    reminder: SystemReminder,
    injected_list: &mut Vec<SystemReminder>,
) {
    if requeue_for_future_redelivery {
        state
            .store
            .write()
            .await
            .enqueue_reminder(session_id, reminder.clone());
    }
    injected_list.push(reminder);
}

fn log_gate_dropped(session_id: &str, reminder: &SystemReminder, reason: &str) {
    tracing::debug!(
        session_id = %session_id,
        reason,
        source = ?reminder.source,
        "injection gate dropped a queued reminder instead of redelivering it"
    );
}

fn log_inject_failed(session_id: &str, reminder: &SystemReminder) {
    tracing::warn!(
        session_id = %session_id,
        source = ?reminder.source,
        "steerer reminder inject failed — requeueing"
    );
}

async fn unclaim_mailbox_message_after_failed_inject(
    state: &AppState,
    session_id: &str,
    reminder: &SystemReminder,
) {
    let ReminderSource::SessionMailbox { message_uuid, .. } = &reminder.source else {
        return;
    };
    let Some(persist) = &state.persist else {
        return;
    };
    if let Err(e) = persist.launch().unclaim_message(*message_uuid).await {
        log_mailbox_unclaim_failed(session_id, *message_uuid, &e);
    }
}

fn log_mailbox_unclaim_failed(session_id: &str, message_uuid: uuid::Uuid, e: &PersistError) {
    tracing::warn!(
        session_id = %session_id,
        %message_uuid,
        error = %e,
        "mailbox unclaim after failed inject failed"
    );
}
