use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use uuid::Uuid;

use super::candidates::{Mail, Reply, Sent};
use super::{CONSUMER, Candidate, POINT, QUESTION_SET, WHICH, asked_again, features, key};
use crate::llm::decisions::learning::gather::earliest;
use crate::llm::decisions::learning::training_set::Example;
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced, made_from, origin_read};
use crate::store::persistence::{PersistError, PersistHandle};

pub const EXPLICIT_PARENT: &str = "explicit_parent";
pub const REPLY_ACTION: &str = "reply_action";
pub const NEW_SUBJECT: &str = "new_subject";
const VERSION: i32 = 1;
const LOOK_BACK_DAYS: i64 = 180;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct StatedReply {
    pub message_uuid: Uuid,
    pub queued_at: DateTime<Utc>,
    pub body: String,
    pub from_session_id: i64,
    pub group_key: String,
    pub parent: Option<Uuid>,
    pub source_key: String,
    pub stated_by: String,
    pub last_sent_at: Option<DateTime<Utc>>,
    pub received: sqlx::types::Json<Vec<Received>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Received {
    pub id: Uuid,
    pub queued_at: DateTime<Utc>,
    pub body: String,
}

fn candidates_of(stated: &StatedReply) -> Vec<Candidate> {
    let mail = Mail {
        received: stated
            .received
            .iter()
            .map(|mail| Sent {
                id: mail.id,
                queued_at: mail.queued_at,
                body: mail.body.clone(),
            })
            .collect(),
        sent: stated
            .last_sent_at
            .map(|queued_at| Sent {
                id: Uuid::nil(),
                queued_at,
                body: String::new(),
            })
            .into_iter()
            .collect(),
    };
    let reply = Reply {
        id: Some(stated.message_uuid),
        body: &stated.body,
        written_at: stated.queued_at,
    };
    mail.answerable(&reply, None)
}

pub fn example(stated: &StatedReply) -> Option<NewExample> {
    let candidates = candidates_of(stated);
    let (source, target, least) = match stated.parent {
        Some(parent) => {
            let at = candidates.iter().position(|one| one.id == parent)?;
            let source = if stated.stated_by == REPLY_ACTION {
                REPLY_ACTION
            } else {
                EXPLICIT_PARENT
            };
            (source, key(at), 2)
        }
        None => (NEW_SUBJECT, super::NONE.to_owned(), 1),
    };
    if candidates.len() < least {
        return None;
    }
    let reply = Reply {
        id: Some(stated.message_uuid),
        body: &stated.body,
        written_at: stated.queued_at,
    };
    let messages = std::iter::once(origin_read("message", stated.message_uuid, &stated.body))
        .chain(
            candidates
                .iter()
                .map(|one| origin_read("message", one.id, &one.body)),
        );
    Some(NewExample {
        point: POINT.to_owned(),
        variant: QUESTION_SET.to_owned(),
        axis: WHICH.to_owned(),
        item_key: format!("message:{}", stated.message_uuid),
        group_key: stated.group_key.clone(),
        session_id: Some(stated.from_session_id),
        decided_at: stated.queued_at,
        available_at: stated.queued_at,
        features: features::of_choice(&reply, &candidates),
        target,
        incumbent: None,
        ask: Some(made_from(asked_again(&stated.body, &candidates), messages)),
        writer: "session".to_owned(),
        source: source.to_owned(),
        source_version: VERSION,
        source_key: stated.source_key.clone(),
    })
}

async fn stated_since(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<StatedReply>, PersistError> {
    Ok(crate::metrics::time_db("mail_reply_evidence", async {
        sqlx::query_as(include_str!("evidence.sql"))
            .bind(since)
            .fetch_all(persist.background_pool())
            .await
    })
    .await?)
}

pub async fn read_again(
    persist: &PersistHandle,
    wanted: &[Example],
) -> Result<Vec<NewExample>, PersistError> {
    let Some(first) = earliest(wanted, POINT) else {
        return Ok(Vec::new());
    };
    let since = first.min(Utc::now() - Duration::days(LOOK_BACK_DAYS));
    let stated = stated_since(persist, since).await?;
    Ok(stated.iter().filter_map(example).collect())
}

pub async fn sync(persist: &PersistHandle) -> Result<Synced, PersistError> {
    confirm_linked(persist).await?;
    let since = Utc::now() - Duration::days(LOOK_BACK_DAYS);
    let stated = stated_since(persist, since).await?;
    let examples: Vec<NewExample> = stated.iter().filter_map(example).collect();
    tracing::debug!(
        stated = stated.len(),
        left_out = stated.len() - examples.len(),
        "mail_reply_link: replies whose sender said what they answer"
    );
    let store = crate::llm::decisions::store(persist);
    let mut synced = Synced::default();
    for source in [EXPLICIT_PARENT, REPLY_ACTION, NEW_SUBJECT] {
        let scope = SyncScope {
            point: POINT.to_owned(),
            source: source.to_owned(),
            source_version: VERSION,
            since,
        };
        let of_source: Vec<NewExample> = examples
            .iter()
            .filter(|example| example.source == source)
            .cloned()
            .collect();
        synced = synced.and(store.sync_learning_examples(&scope, &of_source).await?);
    }
    Ok(synced)
}

pub(super) async fn confirm_linked(persist: &PersistHandle) -> Result<(), PersistError> {
    crate::metrics::time_db("mail_reply_confirm", async {
        sqlx::query(include_str!("confirm.sql"))
            .bind(CONSUMER)
            .execute(persist.background_pool())
            .await
    })
    .await?;
    Ok(())
}

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;
