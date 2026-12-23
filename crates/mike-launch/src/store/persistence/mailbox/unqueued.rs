use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistError;
use crate::store::persistence::feed_memo::{Memo, Scope};

use super::types::MailboxMessageRow;

struct NothingUnqueuedMemo(Memo<()>);

impl Default for NothingUnqueuedMemo {
    fn default() -> Self {
        Self(Memo::new(Scope {
            tables: &[],
            per_session: &[
                RowChangedTable::MailboxMessages,
                RowChangedTable::LaunchLaunches,
            ],
        }))
    }
}

impl crate::store::persistence::launch_repo::LaunchDb<'_> {
    pub async fn fetch_mail_for_drain(
        self,
        to_session_uuid: uuid::Uuid,
        limit: i64,
    ) -> Result<Vec<MailboxMessageRow>, PersistError> {
        let nothing = self.memo::<NothingUnqueuedMemo>();
        let memo = self.feed_memos.bound(&nothing.0);
        if memo
            .as_ref()
            .is_some_and(|memo| memo.get(to_session_uuid).is_some())
        {
            return Ok(Vec::new());
        }
        let ticket = memo.as_ref().map(|memo| memo.ticket());
        let rows = self.read_mail_for_drain(to_session_uuid, limit).await?;
        if let (Some(memo), Some(ticket), true) = (memo, ticket, rows.is_empty()) {
            memo.remember(to_session_uuid, ticket, ());
        }
        Ok(rows)
    }

    pub async fn launch_briefs_among(
        self,
        to_session_uuid: uuid::Uuid,
        message_uuids: &[uuid::Uuid],
    ) -> Result<Vec<uuid::Uuid>, PersistError> {
        crate::metrics::time_db("mailbox_launch_briefs_among", async move {
            Ok(sqlx::query_scalar!(
                r#"SELECT l.brief_note_uuid AS "brief_note_uuid!"
                     FROM launch.launches l
                    WHERE l.session_uuid = $1
                      AND l.brief_note_uuid = ANY($2)"#,
                to_session_uuid,
                message_uuids,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    async fn read_mail_for_drain(
        self,
        to_session_uuid: uuid::Uuid,
        limit: i64,
    ) -> Result<Vec<MailboxMessageRow>, PersistError> {
        crate::metrics::time_db("mailbox_fetch_mail_for_drain", async move {
            let rows = sqlx::query!(
                r#"SELECT
                       m.message_uuid      AS "message_uuid!",
                       recip.session_uuid  AS "to_session_uuid!",
                       sender.session_uuid AS "from_session_uuid?",
                       m.body              AS "body!",
                       m.queued_at         AS "queued_at!",
                       m.delivery_attempts AS "delivery_attempts!"
                   FROM mailbox.messages m
                   JOIN sessions.sessions recip  ON recip.id  = m.to_session_id
                   LEFT JOIN sessions.sessions sender ON sender.id = m.from_session_id
                  WHERE recip.session_uuid = $1
                    AND m.sent_request_id IS NULL
                    AND m.sent_at IS NULL
                    AND m.channel_delivered_at IS NULL
                    AND m.claimed_at IS NULL
                    AND m.consumed_at IS NULL
                    AND m.dead_lettered_at IS NULL
                    AND NOT EXISTS (
                        SELECT 1 FROM launch.launches l
                         WHERE l.session_uuid = $1
                           AND l.brief_note_uuid = m.message_uuid)
                  ORDER BY m.id ASC
                  LIMIT $2"#,
                to_session_uuid,
                limit,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| MailboxMessageRow {
                    message_uuid: r.message_uuid,
                    to_session_uuid: r.to_session_uuid,
                    from_session_uuid: r.from_session_uuid,
                    body: r.body,
                    queued_at: r.queued_at,
                    claimed_at: None,
                    sent_request_id: None,
                    sent_at: None,
                    consumed_at: None,
                    dead_lettered_at: None,
                    channel_delivered_at: None,
                    delivery_attempts: r.delivery_attempts,
                    thread_uuid: None,
                    in_reply_to_uuid: None,
                })
                .collect())
        })
        .await
    }
}

#[cfg(test)]
#[path = "unqueued_memo_tests.rs"]
mod memo_tests;
