pub fn mailbox_served(session_id: &str) -> bool {
    crate::client_stages::serves(session_id, crate::client_stages::MAIL)
}

use crate::store::models::{ReminderSource, SystemReminder};

pub fn split_mailbox(pending: Vec<SystemReminder>) -> (Vec<SystemReminder>, Vec<SystemReminder>) {
    pending
        .into_iter()
        .partition(|r| !matches!(r.source, ReminderSource::SessionMailbox { .. }))
}
