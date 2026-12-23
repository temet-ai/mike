use std::ops::Deref;

use crate::injected_replay::{self, RecordKey, TakenOut};
use crate::state::AppState;
use crate::store::models::{ReminderSource, SystemReminder};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch_repo::LaunchPersist as _;

#[derive(Default)]
pub struct CarriedReminders {
    reminders: Vec<SystemReminder>,
    home: Option<Box<Home>>,
}

#[derive(Clone)]
struct Home {
    state: AppState,
    session_id: String,
    replay: Option<RecordKey>,
}

fn refuses_what_the_request_holds(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 400 | 413 | 422)
}

impl Deref for CarriedReminders {
    type Target = [SystemReminder];

    fn deref(&self) -> &Self::Target {
        &self.reminders
    }
}

impl CarriedReminders {
    pub fn new(
        state: &AppState,
        session_id: &str,
        reminders: Vec<SystemReminder>,
        replay: Option<RecordKey>,
    ) -> Self {
        let home = (!reminders.is_empty()).then(|| {
            Box::new(Home {
                state: state.clone(),
                session_id: session_id.to_owned(),
                replay,
            })
        });
        Self { reminders, home }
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

    pub async fn not_delivered(mut self, status: reqwest::StatusCode) {
        if status.is_success() || refuses_what_the_request_holds(status) {
            let mut reminders = std::mem::take(&mut self.reminders);
            if let Some(home) = &self.home {
                if !status.is_success() {
                    reminders = home.give_up_mail(status, reminders).await;
                }
                home.requeue(reminders).await;
            }
            return;
        }
        if let Some(task) = self.spawn_hand_back()
            && let Err(error) = task.await
        {
            tracing::warn!(%error, "handing back what a refused request carried did not finish");
        }
    }

    fn spawn_hand_back(&mut self) -> Option<tokio::task::JoinHandle<()>> {
        let reminders = std::mem::take(&mut self.reminders);
        let home = self.home.take()?;
        if reminders.is_empty() || tokio::runtime::Handle::try_current().is_err() {
            return None;
        }
        let taken_out = home.take_mail_out_of_replay(&reminders);
        let tracker = home.state.tracker.clone();
        Some(crate::observability::spans::spawn_tracked(
            &tracker,
            async move {
                if let Some(persist) = home.state.persist() {
                    home.hand_back_mail(persist, &reminders, taken_out).await;
                }
                home.requeue(reminders).await;
            },
        ))
    }
}

impl Drop for CarriedReminders {
    fn drop(&mut self) {
        drop(self.spawn_hand_back());
    }
}

impl Home {
    fn take_mail_out_of_replay(&self, reminders: &[SystemReminder]) -> Option<TakenOut> {
        let mail: Vec<&str> = reminders
            .iter()
            .filter(|reminder| mail_uuid(reminder).is_some())
            .map(|reminder| reminder.payload.as_str())
            .collect();
        let key = self.replay.as_ref().filter(|_| !mail.is_empty())?;
        self.state.injected_replay.take_out(key, &mail)
    }

    async fn hand_back_mail(
        &self,
        persist: &PersistHandle,
        reminders: &[SystemReminder],
        taken_out: Option<TakenOut>,
    ) {
        let mail: Vec<uuid::Uuid> = reminders.iter().filter_map(mail_uuid).collect();
        if mail.is_empty() {
            return;
        }
        let handed_back = persist
            .launch()
            .hand_back_refused_mail(&mail)
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(session_id = %self.session_id, ?mail, %error, "mail in a refused request could not be handed back, so only an unchanged re-send carries it");
                Vec::new()
            });
        let Some((key, mut out)) = self.replay.as_ref().zip(taken_out) else {
            return;
        };
        if handed_back.len() < mail.len() {
            self.state.injected_replay.put_back(key, out);
            let returned: Vec<SystemReminder> = reminders
                .iter()
                .filter(|reminder| mail_uuid(reminder).is_some_and(|m| handed_back.contains(&m)))
                .cloned()
                .collect();
            let Some(again) = self.take_mail_out_of_replay(&returned) else {
                return;
            };
            out = again;
        }
        if let Err(error) = injected_replay::store::replace(persist, key, &out.left).await {
            tracing::warn!(session_id = %self.session_id, %error, "injected replay: could not store that refused mail was taken out, so a full re-send after a restart repeats it");
        }
    }

    async fn give_up_mail(
        &self,
        status: reqwest::StatusCode,
        reminders: Vec<SystemReminder>,
    ) -> Vec<SystemReminder> {
        let (mail, others): (Vec<_>, Vec<_>) = reminders
            .into_iter()
            .partition(|reminder| mail_uuid(reminder).is_some());
        let mail: Vec<uuid::Uuid> = mail.iter().filter_map(mail_uuid).collect();
        if !mail.is_empty() {
            tracing::warn!(session_id = %self.session_id, status = status.as_u16(), ?mail, "Anthropic refused what the request holds; its mail is not added to a later prompt, only this message sent again carries it");
            let mut store = self.state.store.write().await;
            for message in mail {
                store.remove_mailbox_reminder(&self.session_id, message);
            }
        }
        others
    }

    async fn requeue(&self, reminders: Vec<SystemReminder>) {
        let mut store = self.state.store.write().await;
        for reminder in reminders.into_iter().rev() {
            crate::injection::not_received(&self.session_id, &reminder);
            store.requeue_reminder(&self.session_id, reminder);
        }
    }
}

fn mail_uuid(reminder: &SystemReminder) -> Option<uuid::Uuid> {
    match &reminder.source {
        ReminderSource::SessionMailbox { message_uuid, .. } => Some(*message_uuid),
        _ => None,
    }
}
