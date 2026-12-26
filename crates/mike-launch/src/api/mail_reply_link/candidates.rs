use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use crate::base_state::BaseState;
use crate::store::persistence::launch_repo::LaunchPersist as _;

const MOST: usize = 8;
const LOOK_BACK_HOURS: i64 = 24;

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub id: Uuid,
    pub queued_at: DateTime<Utc>,
    pub body: String,
    pub came_after_last_sent: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Reply<'a> {
    pub id: Option<Uuid>,
    pub body: &'a str,
    pub written_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub id: Uuid,
    pub queued_at: DateTime<Utc>,
    pub body: String,
}

#[derive(Debug, Default)]
pub struct Mail {
    pub received: Vec<Sent>,
    pub sent: Vec<Sent>,
}

impl Mail {
    pub fn sent_at(&self, message: Uuid) -> Option<DateTime<Utc>> {
        self.sent
            .iter()
            .find(|mail| mail.id == message)
            .map(|mail| mail.queued_at)
    }

    pub fn answerable(&self, reply: &Reply<'_>, only: Option<&[Uuid]>) -> Vec<Candidate> {
        let since = reply.written_at - Duration::hours(LOOK_BACK_HOURS);
        let last_sent = self
            .sent
            .iter()
            .filter(|mail| Some(mail.id) != reply.id && mail.queued_at < reply.written_at)
            .map(|mail| mail.queued_at)
            .max();
        let mut found: Vec<Candidate> = self
            .received
            .iter()
            .filter(|mail| mail.queued_at < reply.written_at && mail.queued_at >= since)
            .filter(|mail| only.is_none_or(|ids| ids.contains(&mail.id)))
            .map(|mail| Candidate {
                id: mail.id,
                queued_at: mail.queued_at,
                body: mail.body.clone(),
                came_after_last_sent: last_sent.is_none_or(|last| mail.queued_at > last),
            })
            .collect();
        found.sort_by_key(|candidate| (candidate.queued_at, candidate.id));
        let from = found.len().saturating_sub(MOST);
        found.split_off(from)
    }
}

pub async fn mail_between(
    state: &BaseState,
    replier: Uuid,
    recipient: Uuid,
) -> Result<Mail, StatusCode> {
    let persist = state.persist().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let rows = persist
        .launch()
        .fetch_for_session_with_activity(replier)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let received = rows
        .inbox
        .into_iter()
        .map(|mail| mail.row)
        .filter(|row| row.from_session_uuid == Some(recipient));
    let sent = rows
        .outbox
        .into_iter()
        .map(|mail| mail.row)
        .filter(|row| row.to_session_uuid == recipient);
    Ok(Mail {
        received: received
            .map(|row| Sent {
                id: row.message_uuid,
                queued_at: row.queued_at,
                body: row.body,
            })
            .collect(),
        sent: sent
            .map(|row| Sent {
                id: row.message_uuid,
                queued_at: row.queued_at,
                body: String::new(),
            })
            .collect(),
    })
}

#[cfg(test)]
#[path = "candidates_tests.rs"]
mod tests;
