use std::ops::Deref;

use crate::injected_replay::{self, RecordKey};
use crate::state::AppState;
use crate::store::models::{ReminderSource, SystemReminder};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::mailbox::HandBack;

#[derive(Default)]
pub struct CarriedReminders {
    reminders: Vec<SystemReminder>,
    home: Option<Home>,
}

#[derive(Clone)]
struct Home {
    state: AppState,
    session_id: String,
    replay: Option<RecordKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    RequestItself,
    Unanswered,
}

impl Refused {
    pub fn by(status: reqwest::StatusCode) -> Self {
        match status.as_u16() {
            400 | 413 | 422 => Self::RequestItself,
            _ => Self::Unanswered,
        }
    }
}

impl Deref for CarriedReminders {
    type Target = [SystemReminder];

    fn deref(&self) -> &Self::Target {
        &self.reminders
    }
}

impl CarriedReminders {
    pub fn new(state: &AppState, session_id: &str, reminders: Vec<SystemReminder>) -> Self {
        let home = (!reminders.is_empty()).then(|| Home {
            state: state.clone(),
            session_id: session_id.to_owned(),
            replay: None,
        });
        Self { reminders, home }
    }

    pub fn recorded_for_replay(&mut self, key: Option<RecordKey>) {
        if let Some(home) = &mut self.home {
            home.replay = key;
        }
    }

    pub fn take_delivered(
        &mut self,
        delivered: impl Fn(&SystemReminder) -> bool,
    ) -> Vec<SystemReminder> {
        let (taken, left) = std::mem::take(&mut self.reminders)
            .into_iter()
            .partition(delivered);
        self.reminders = left;
        taken
    }

    pub async fn hand_back(mut self, refused: Refused) {
        if let Some(task) = self.spawn_hand_back(refused)
            && let Err(error) = task.await
        {
            tracing::warn!(%error, "handing back what a refused request carried did not finish");
        }
    }

    fn spawn_hand_back(&mut self, refused: Refused) -> Option<tokio::task::JoinHandle<()>> {
        let reminders = std::mem::take(&mut self.reminders);
        let home = self.home.take()?;
        if reminders.is_empty() || tokio::runtime::Handle::try_current().is_err() {
            return None;
        }
        let tracker = home.state.tracker.clone();
        Some(crate::observability::spans::spawn_tracked(
            &tracker,
            async move { home.take_back(reminders, refused).await },
        ))
    }
}

impl Drop for CarriedReminders {
    fn drop(&mut self) {
        self.reminders
            .retain(|reminder| mail_uuid(reminder).is_some());
        drop(self.spawn_hand_back(Refused::Unanswered));
    }
}

impl Home {
    async fn take_back(&self, reminders: Vec<SystemReminder>, refused: Refused) {
        if let Some(persist) = self.state.persist() {
            self.take_mail_out_of_replay(persist, &reminders).await;
            for message in reminders.iter().filter_map(mail_uuid) {
                self.hand_back_mail(persist, message, refused).await;
            }
        }
        let mut store = self.state.store.write().await;
        for reminder in reminders.into_iter().rev() {
            store.requeue_reminder(&self.session_id, reminder);
        }
    }

    async fn take_mail_out_of_replay(&self, persist: &PersistHandle, reminders: &[SystemReminder]) {
        let mail: Vec<&str> = reminders
            .iter()
            .filter(|reminder| mail_uuid(reminder).is_some())
            .map(|reminder| reminder.payload.as_str())
            .collect();
        let Some(key) = self.replay.as_ref().filter(|_| !mail.is_empty()) else {
            return;
        };
        let registry = &self.state.injected_replay;
        if let Err(error) = injected_replay::store::take_out(persist, registry, key, &mail).await {
            tracing::warn!(session_id = %self.session_id, %error, "injected replay: could not store that refused mail was taken out, so a full re-send after a restart repeats it");
        }
    }

    async fn hand_back_mail(
        &self,
        persist: &PersistHandle,
        message_uuid: uuid::Uuid,
        refused: Refused,
    ) {
        match persist
            .launch()
            .hand_back_refused_message(message_uuid, refused == Refused::RequestItself)
            .await
        {
            Ok(HandBack::Queued) => {}
            Ok(HandBack::GivenUp) => self.tell_sender(persist, message_uuid).await,
            Ok(HandBack::DeliveredElsewhere) => {
                tracing::debug!(session_id = %self.session_id, %message_uuid, "refused mail was not handed back: it reached the session another way");
            }
            Err(error) => {
                tracing::warn!(session_id = %self.session_id, %message_uuid, %error, "mail in a refused request could not be handed back, so the session does not get it");
            }
        }
    }

    async fn tell_sender(&self, persist: &PersistHandle, message_uuid: uuid::Uuid) {
        if let Err(error) = persist
            .launch()
            .tell_sender_not_delivered(message_uuid)
            .await
        {
            tracing::warn!(session_id = %self.session_id, %message_uuid, %error, "telling the sender that a request with its mail was refused failed");
        }
    }
}

fn mail_uuid(reminder: &SystemReminder) -> Option<uuid::Uuid> {
    match &reminder.source {
        ReminderSource::SessionMailbox { message_uuid, .. } => Some(*message_uuid),
        _ => None,
    }
}
