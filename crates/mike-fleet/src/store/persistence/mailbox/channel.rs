use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistError;
use crate::store::persistence::feed_memo::{Memo, Scope};

use super::types::ClaimedChannelMessageRow;

#[derive(Clone, Copy)]
struct FoundEmpty {
    honour_held: bool,
    claim: Option<uuid::Uuid>,
}

struct EmptyChannelMemo(Memo<FoundEmpty>);

impl Default for EmptyChannelMemo {
    fn default() -> Self {
        Self(Memo::new(Scope {
            tables: &[],
            per_session: &[RowChangedTable::MailboxMessages],
        }))
    }
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    pub async fn claim_channel_messages(
        self,
        to_session_uuid: uuid::Uuid,
        limit: i64,
    ) -> Result<Vec<ClaimedChannelMessageRow>, PersistError> {
        self.claim_channel_messages_honouring(to_session_uuid, limit, false, None)
            .await
    }

    pub async fn claim_channel_messages_honouring(
        self,
        to_session_uuid: uuid::Uuid,
        limit: i64,
        honour_held: bool,
        claim: Option<uuid::Uuid>,
    ) -> Result<Vec<ClaimedChannelMessageRow>, PersistError> {
        let empty = self.memo::<EmptyChannelMemo>();
        let memo = self.feed_memos.bound(&empty.0);
        if memo
            .as_ref()
            .and_then(|memo| memo.get(to_session_uuid))
            .is_some_and(|found| found.claim == claim && (!found.honour_held || honour_held))
        {
            return Ok(Vec::new());
        }
        let ticket = memo.as_ref().map(|memo| memo.ticket());
        let claimed = self
            .claim_channel_rows(to_session_uuid, limit, honour_held, claim)
            .await?;
        if let (Some(memo), Some(ticket), true) = (memo, ticket, claimed.is_empty()) {
            memo.remember(to_session_uuid, ticket, FoundEmpty { honour_held, claim });
        }
        Ok(claimed)
    }

    async fn claim_channel_rows(
        self,
        to_session_uuid: uuid::Uuid,
        limit: i64,
        honour_held: bool,
        claim: Option<uuid::Uuid>,
    ) -> Result<Vec<ClaimedChannelMessageRow>, PersistError> {
        crate::metrics::time_db("mailbox_claim_channel_messages", async move {
            let rows = sqlx::query!(
                r#"WITH to_claim AS (
                       SELECT m.id
                         FROM mailbox.messages m
                         JOIN sessions.sessions recip ON recip.id = m.to_session_id
                        WHERE recip.session_uuid = $1
                          AND m.claimed_at IS NULL
                          AND m.sent_request_id IS NULL
                          AND m.consumed_at IS NULL
                          AND m.dead_lettered_at IS NULL
                          AND (m.channel_claim = $4
                               OR (m.channel_delivered_at IS NULL
                                   AND (NOT $3 OR NOT m.held_until_turn)))
                          -- Launch-brief mail is pushed over Remote Control only:
                          -- Claude Code frames a channel message as untrusted data
                          -- and will not act on a brief delivered that way.
                          AND NOT EXISTS (
                              SELECT 1 FROM launch.launches l
                               WHERE l.brief_note_uuid = m.message_uuid)
                        ORDER BY m.channel_delivered_at IS NULL, m.id
                        LIMIT $2
                        FOR UPDATE OF m
                   ),
                   claimed AS (
                       UPDATE mailbox.messages m
                          SET channel_delivered_at = now(),
                              channel_claim = $4,
                              delivery_attempts = m.delivery_attempts + 1
                         FROM to_claim
                        WHERE m.id = to_claim.id
                    RETURNING m.id, m.message_uuid, m.to_session_id, m.from_session_id,
                              m.body, m.queued_at, m.delivery_attempts, m.thread_id,
                              m.in_reply_to_id
                   )
                   SELECT
                       c.message_uuid       AS "message_uuid!",
                       recip.session_uuid   AS "to_session_uuid!",
                       sender.session_uuid  AS "from_session_uuid?",
                       sg.display_name      AS "from_display_name?",
                       sg.role              AS "from_role?",
                       c.body               AS "body!",
                       c.queued_at          AS "queued_at!",
                       c.delivery_attempts  AS "delivery_attempts!",
                       th.thread_uuid       AS "thread_uuid?",
                       parent.message_uuid  AS "in_reply_to_uuid?",
                       c.id = (
                           SELECT MIN(p.id) FROM mailbox.messages p
                            WHERE p.to_session_id = c.to_session_id
                       ) AS "first_for_recipient!"
                   FROM claimed c
                   JOIN sessions.sessions recip ON recip.id = c.to_session_id
                   LEFT JOIN sessions.sessions sender ON sender.id = c.from_session_id
                   LEFT JOIN sessions.session_goals sg ON sg.session_id = c.from_session_id
                   LEFT JOIN mailbox.threads th ON th.id = c.thread_id
                   LEFT JOIN mailbox.messages parent ON parent.id = c.in_reply_to_id
                  ORDER BY c.id ASC"#,
                to_session_uuid,
                limit,
                honour_held,
                claim,
            )
            .fetch_all(&self.pool)
            .await?;
            let mut claimed = Vec::with_capacity(rows.len());
            for r in rows {
                let from_label = match r.from_session_uuid {
                    Some(from) => self.sender_label(from).await,
                    None => None,
                };
                claimed.push(ClaimedChannelMessageRow {
                    message_uuid: r.message_uuid,
                    to_session_uuid: r.to_session_uuid,
                    from_session_uuid: r.from_session_uuid,
                    from_display_name: r.from_display_name,
                    from_role: r.from_role,
                    body: r.body,
                    queued_at: r.queued_at,
                    delivery_attempts: r.delivery_attempts,
                    thread_uuid: r.thread_uuid,
                    in_reply_to_uuid: r.in_reply_to_uuid,
                    first_for_recipient: r.first_for_recipient,
                    from_label,
                });
            }
            Ok(claimed)
        })
        .await
    }

    pub async fn release_channel_messages(
        self,
        to_session_uuid: uuid::Uuid,
        message_uuids: Vec<uuid::Uuid>,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("mailbox_release_channel_messages", async move {
            let result = sqlx::query!(
                "UPDATE mailbox.messages m
                    SET channel_delivered_at = NULL
                   FROM sessions.sessions recip
                  WHERE recip.id = m.to_session_id
                    AND recip.session_uuid = $1
                    AND m.message_uuid = ANY($2)
                    AND m.channel_delivered_at IS NOT NULL
                    AND m.consumed_at IS NULL
                    AND m.dead_lettered_at IS NULL",
                to_session_uuid,
                &message_uuids,
            )
            .execute(&self.pool)
            .await?;
            Ok(result.rows_affected())
        })
        .await
    }
}
