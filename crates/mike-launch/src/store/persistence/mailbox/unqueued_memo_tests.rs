use crate::store::persistence::launch_repo::LaunchPersist as _;

use uuid::Uuid;

use crate::change_feed::ChangeFeed;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

#[tokio::test]
async fn drain_after_finding_no_unqueued_mail_answers_from_memory_until_the_mailbox_moves()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let here = PersistHandle::connect(&db.database_url).await?;
    let other = PersistHandle::connect(&db.database_url).await?;
    let feed = ChangeFeed::new();
    here.attach_change_feed(feed.clone());
    let session = Uuid::new_v4();
    here.launch()
        .ensure_session_exists(&session.to_string())
        .await?;
    assert!(
        here.launch()
            .fetch_mail_for_drain(session, 256)
            .await?
            .is_empty()
    );

    let message = Uuid::new_v4();
    other
        .launch()
        .insert_message(message, session, None, "queued elsewhere")
        .await?
        .ok_or_else(|| anyhow::anyhow!("mail was not queued"))?;
    assert!(
        here.launch()
            .fetch_mail_for_drain(session, 256)
            .await?
            .is_empty(),
        "the insert has not reached the feed, so the empty answer is still remembered"
    );

    feed.record(RowChangedTable::MailboxMessages, Some(&session.to_string()));
    let drained: Vec<Uuid> = here
        .launch()
        .fetch_mail_for_drain(session, 256)
        .await?
        .into_iter()
        .map(|row| row.message_uuid)
        .collect();
    assert_eq!(drained, vec![message]);
    db.cleanup().await
}
