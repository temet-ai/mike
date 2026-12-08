use super::AbortCause;
use crate::store::models::RequestId;
use crate::store::persistence::{PersistHandle, request_write::IdMode, test_support};

async fn pending_request(handle: &PersistHandle, id: u64) -> anyhow::Result<()> {
    let session = uuid::Uuid::new_v4().to_string();
    let mut req = crate::store::tests::make_test_request(Some(RequestId::from_raw(id)), &session);
    req.turn_origin = "primary".into();
    req.turn_type = "user_prompt".into();
    handle
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await?;
    Ok(())
}

async fn error_messages(handle: &PersistHandle, id: u64) -> anyhow::Result<Vec<String>> {
    Ok(
        sqlx::query_scalar("SELECT message FROM requests.errors WHERE request_id = $1")
            .bind(id as i64)
            .fetch_all(&handle.pool)
            .await?,
    )
}

#[tokio::test]
async fn close_aborted_request_client_cancelled_records_cancellation_not_stream_abort()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    pending_request(&handle, 930001).await?;
    pending_request(&handle, 930002).await?;
    pending_request(&handle, 930003).await?;

    handle
        .close_aborted_request(930001, AbortCause::ClientCancelled)
        .await?;
    handle
        .close_aborted_request(930002, AbortCause::StreamCutShort)
        .await?;
    handle
        .close_aborted_request(930003, AbortCause::UpstreamFailed)
        .await?;

    assert_eq!(
        error_messages(&handle, 930001).await?,
        vec!["client cancelled"]
    );
    assert_eq!(
        error_messages(&handle, 930002).await?,
        vec!["stream aborted"]
    );
    assert_eq!(
        error_messages(&handle, 930003).await?,
        vec!["upstream failed before a response"]
    );
    db.cleanup().await?;
    Ok(())
}

#[test]
fn abort_cause_messages_are_distinct_per_cause() {
    let messages = [
        AbortCause::ClientCancelled.error_message(),
        AbortCause::UpstreamFailed.error_message(),
        AbortCause::StreamCutShort.error_message(),
    ];
    assert_ne!(messages[0], messages[1]);
    assert_ne!(messages[0], messages[2]);
    assert_ne!(messages[1], messages[2]);
}
