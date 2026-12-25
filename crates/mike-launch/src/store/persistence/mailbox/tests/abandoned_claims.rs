use uuid::Uuid;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::acquire_ephemeral_db;

async fn claimed_mail(handle: &PersistHandle, minutes_ago: i32) -> anyhow::Result<Uuid> {
    let recipient = Uuid::new_v4();
    let message = Uuid::new_v4();
    handle
        .launch()
        .ensure_session_exists(&recipient.to_string())
        .await?;
    handle
        .launch()
        .insert_message(message, recipient, None, "waiting")
        .await?;
    sqlx::query(
        "UPDATE mailbox.messages SET claimed_at = now() - make_interval(mins => $2)
          WHERE message_uuid = $1",
    )
    .bind(message)
    .bind(minutes_ago)
    .execute(handle.pool())
    .await?;
    Ok(message)
}

async fn set(handle: &PersistHandle, message: Uuid, column: &str) -> anyhow::Result<()> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE mailbox.messages SET {column} = now() WHERE message_uuid = $1"
    )))
    .bind(message)
    .execute(handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn release_abandoned_claims_frees_only_old_claims_with_no_delivery() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let handle = db.persist().await?;
    let abandoned = claimed_mail(&handle, 6).await?;
    let in_flight = claimed_mail(&handle, 4).await?;
    let mut settled = vec![in_flight];
    for column in [
        "sent_at",
        "channel_delivered_at",
        "consumed_at",
        "dead_lettered_at",
    ] {
        let message = claimed_mail(&handle, 6).await?;
        set(&handle, message, column).await?;
        settled.push(message);
    }
    let taken_by_codex = claimed_mail(&handle, 6).await?;
    sqlx::query(
        "INSERT INTO mailbox.outbox (message_uuid, to_session, runtime, body, generation)
         VALUES ($1, $2, 'codex', 'waiting', 0)",
    )
    .bind(taken_by_codex)
    .bind(Uuid::new_v4())
    .execute(handle.pool())
    .await?;
    settled.push(taken_by_codex);

    assert_eq!(handle.launch().release_abandoned_claims().await?, 1);

    assert!(
        handle.launch().claim_message(abandoned).await?,
        "the released message can be claimed for delivery again"
    );
    let still_claimed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mailbox.messages
          WHERE message_uuid = ANY($1) AND claimed_at IS NOT NULL",
    )
    .bind(&settled)
    .fetch_one(handle.pool())
    .await?;
    assert_eq!(still_claimed, i64::try_from(settled.len())?);
    db.cleanup().await?;
    Ok(())
}
