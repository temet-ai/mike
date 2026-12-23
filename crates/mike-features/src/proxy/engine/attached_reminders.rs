use std::ops::Deref;

use uuid::Uuid;

use crate::state::AppState;
use crate::store::models::{ReminderSource, SystemReminder};
use crate::store::persistence::launch_repo::LaunchPersist as _;

pub struct AttachedReminders {
    origin: Option<(AppState, String)>,
    reminders: Vec<SystemReminder>,
}

impl AttachedReminders {
    pub fn none() -> Self {
        Self {
            origin: None,
            reminders: Vec::new(),
        }
    }

    pub fn new(state: &AppState, session_id: &str, reminders: Vec<SystemReminder>) -> Self {
        Self {
            origin: Some((state.clone(), session_id.to_owned())),
            reminders,
        }
    }

    pub fn answered(mut self) -> Vec<SystemReminder> {
        std::mem::take(&mut self.reminders)
    }
}

impl Deref for AttachedReminders {
    type Target = [SystemReminder];

    fn deref(&self) -> &Self::Target {
        &self.reminders
    }
}

impl Drop for AttachedReminders {
    fn drop(&mut self) {
        let Some((state, session_id)) = self.origin.take() else {
            return;
        };
        if self.reminders.is_empty() || tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let reminders = std::mem::take(&mut self.reminders);
        tracing::debug!(
            session_id = %session_id,
            count = reminders.len(),
            "the request ended before Anthropic answered it; its reminders go back in the queue"
        );
        state.tracker.clone().spawn(async move {
            give_back(&state, &session_id, reminders).await;
        });
    }
}

pub async fn give_back(state: &AppState, session_id: &str, reminders: Vec<SystemReminder>) {
    let (mail, ready): (Vec<_>, Vec<_>) = reminders
        .into_iter()
        .partition(|reminder| matches!(reminder.source, ReminderSource::SessionMailbox { .. }));
    queue_again(state, session_id, ready).await;
    leave_to_the_next_drain(state, session_id, mail).await;
}

pub async fn give_up_mail(state: &AppState, session_id: &str, message_uuid: Uuid) {
    state
        .store
        .write()
        .await
        .remove_mailbox_reminder(session_id, message_uuid);
}

async fn leave_to_the_next_drain(state: &AppState, session_id: &str, mail: Vec<SystemReminder>) {
    let mut released = Vec::new();
    for reminder in mail {
        let ReminderSource::SessionMailbox { message_uuid, .. } = reminder.source else {
            continue;
        };
        if release_mail_claim(state, session_id, message_uuid).await {
            released.push((message_uuid, reminder));
        }
    }
    if released.is_empty() {
        return;
    }
    let only_in_the_queue = launch_briefs_among(state, session_id, &released).await;
    let mut store = state.store.write().await;
    for (message_uuid, reminder) in released.into_iter().rev() {
        store.remove_mailbox_reminder(session_id, message_uuid);
        if only_in_the_queue.contains(&message_uuid) {
            store.requeue_reminder(session_id, reminder);
        }
    }
}

async fn launch_briefs_among(
    state: &AppState,
    session_id: &str,
    mail: &[(Uuid, SystemReminder)],
) -> Vec<Uuid> {
    let messages: Vec<Uuid> = mail.iter().map(|(message_uuid, _)| *message_uuid).collect();
    let (Some(persist), Ok(session)) = (state.persist(), session_id.parse()) else {
        return messages;
    };
    match persist
        .launch()
        .launch_briefs_among(session, &messages)
        .await
    {
        Ok(briefs) => briefs,
        Err(e) => {
            tracing::warn!(error = %e, "could not tell launch briefs from other mail, so all of it waits in memory for the session's next request");
            messages
        }
    }
}

async fn queue_again(state: &AppState, session_id: &str, reminders: Vec<SystemReminder>) {
    if reminders.is_empty() {
        return;
    }
    let mut store = state.store.write().await;
    for reminder in reminders.into_iter().rev() {
        store.requeue_reminder(session_id, reminder);
    }
}

async fn release_mail_claim(state: &AppState, session_id: &str, message_uuid: Uuid) -> bool {
    let Some(persist) = state.persist() else {
        return false;
    };
    match persist.launch().unclaim_message(message_uuid).await {
        Ok(released) => released,
        Err(e) => {
            tracing::warn!(
                session_id = %session_id,
                %message_uuid,
                error = %e,
                "the claim on a message was not released after its request got no answer, so the session's next request leaves the message out"
            );
            false
        }
    }
}
