use std::ops::Deref;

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
    for reminder in &mail {
        release_mail_claim(state, session_id, reminder).await;
    }
    queue_again(state, session_id, mail).await;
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

async fn release_mail_claim(state: &AppState, session_id: &str, reminder: &SystemReminder) {
    let (ReminderSource::SessionMailbox { message_uuid, .. }, Some(persist)) =
        (&reminder.source, state.persist())
    else {
        return;
    };
    if let Err(e) = persist.launch().unclaim_message(*message_uuid).await {
        tracing::warn!(
            session_id = %session_id,
            %message_uuid,
            error = %e,
            "the claim on a message was not released after its request got no answer, so the session's next request leaves the message out"
        );
    }
}
