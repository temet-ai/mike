use std::collections::HashMap;

use chrono::{TimeDelta, Utc};
use uuid::Uuid;

use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::acquire_ephemeral_db;

const REFUSED_REQUEST: i64 = 7;

#[tokio::test]
async fn hand_back_refused_mail_frees_only_what_no_other_route_delivered() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = db.persist().await?;
    let session = Uuid::new_v4();
    persist
        .launch()
        .ensure_session_exists(&session.to_string())
        .await?;
    let messages: HashMap<String, Uuid> = sqlx::query_as(
        "INSERT INTO mailbox.messages
                (message_uuid, to_session_id, body, claimed_at, sent_at, delivery_attempts,
                 consumed_at, channel_delivered_at, next_retry_at)
         SELECT gen_random_uuid(), s.id, m.body, m.claimed, m.sent, m.attempts,
                m.consumed, m.channel, m.retry
           FROM sessions.sessions s,
                (VALUES ('claimed', now(), NULL::timestamptz, 0, NULL::timestamptz,
                         NULL::timestamptz, NULL::timestamptz),
                        ('stamped', now(), now(), 1, NULL, NULL, NULL),
                        ('consumed', now(), now(), 1, now(), NULL, NULL),
                        ('by channel', NULL, NULL, 1, NULL, now(), NULL),
                        ('redelivered', now(), now(), 1, NULL, NULL, now()))
                AS m(body, claimed, sent, attempts, consumed, channel, retry)
          WHERE s.session_uuid = $1
         RETURNING body, message_uuid",
    )
    .bind(session)
    .fetch_all(persist.pool())
    .await?
    .into_iter()
    .collect();
    let all: Vec<Uuid> = messages.values().copied().collect();

    let mut handed_back = persist.launch().hand_back_refused_mail(&all).await?;
    handed_back.sort();
    let mut expected = [messages["claimed"], messages["stamped"]];
    expected.sort();
    assert_eq!(handed_back, expected);

    let free: Vec<(String, i32)> = sqlx::query_as(
        "SELECT body, delivery_attempts FROM mailbox.messages
          WHERE claimed_at IS NULL AND sent_at IS NULL AND channel_delivered_at IS NULL
          ORDER BY body",
    )
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(free, [("claimed".to_owned(), 0), ("stamped".to_owned(), 0)]);
    let refused_at = Utc::now() - TimeDelta::minutes(1);
    assert!(persist.launch().claim_message(messages["stamped"]).await?);
    for sent_again in [false, true] {
        if sent_again {
            let stamp = persist
                .launch()
                .stamp_mailbox_sent_without_request(messages["stamped"])
                .await?;
            assert!(stamp.is_some());
        }
        assert!(
            !persist
                .launch()
                .link_mailbox_sent_request(messages["stamped"], REFUSED_REQUEST, Some(refused_at))
                .await?,
            "the refused request, stored late, must not count as the delivery"
        );
    }
    db.cleanup().await
}
