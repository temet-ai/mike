use crate::store::persistence::capture_repo::CapturePersist as _;
use crate::store::persistence::request_write::IdMode;
use crate::store::persistence::test_support as test_util;

async fn null_out_flow_admission(pool: &sqlx::PgPool, session_id: &str) -> anyhow::Result<()> {
    sqlx::query!(
        "UPDATE sessions.sessions
                SET flow_capture_version = NULL,
                    flow_admitted_at = NULL,
                    flow_producer = NULL,
                    flow_hook_event_name = NULL,
                    flow_start_source = NULL
              WHERE session_uuid = $1::text::uuid",
        session_id,
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn flow_capture_version(
    pool: &sqlx::PgPool,
    session_id: &str,
) -> anyhow::Result<Option<i32>> {
    Ok(sqlx::query_scalar!(
        "SELECT flow_capture_version FROM sessions.sessions WHERE session_uuid = $1::text::uuid",
        session_id,
    )
    .fetch_one(pool)
    .await?)
}

#[tokio::test]
async fn backfill_admits_pre_existing_null_row_whose_earliest_request_is_message_one()
-> anyhow::Result<()> {
    let Some(db) = test_util::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let session_id = uuid::Uuid::new_v4().to_string();

    let mut request = crate::store::tests::make_test_request(None, &session_id);
    request.message_count = 1;
    handle
        .capture_rows()
        .insert_request_initial(&request, true, IdMode::Mint)
        .await?;
    null_out_flow_admission(&handle.pool, &session_id).await?;
    assert_eq!(flow_capture_version(&handle.pool, &session_id).await?, None);

    let outcome = handle.backfill_admit_complete_capture_sessions().await?;
    assert_eq!(outcome.examined, 1);
    assert_eq!(outcome.admitted, 1);

    let admission = sqlx::query!(
        "SELECT flow_producer, flow_hook_event_name, flow_start_source
                 FROM sessions.sessions WHERE session_uuid = $1::text::uuid",
        session_id,
    )
    .fetch_one(&handle.pool)
    .await?;
    assert_eq!(
        flow_capture_version(&handle.pool, &session_id).await?,
        Some(1)
    );
    assert_eq!(admission.flow_producer.as_deref(), Some("mike"));
    assert_eq!(admission.flow_hook_event_name.as_deref(), Some("capture"));
    assert_eq!(admission.flow_start_source.as_deref(), Some("backfill"));

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn backfill_leaves_partial_capture_session_returning_no_admitted_start() -> anyhow::Result<()>
{
    let Some(db) = test_util::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let session_id = uuid::Uuid::new_v4().to_string();

    let mut request = crate::store::tests::make_test_request(None, &session_id);
    request.message_count = 6;
    handle
        .capture_rows()
        .insert_request_initial(&request, true, IdMode::Mint)
        .await?;
    assert_eq!(
        flow_capture_version(&handle.pool, &session_id).await?,
        None,
        "a first-sighted request with more than one message must never auto-admit"
    );

    let outcome = handle.backfill_admit_complete_capture_sessions().await?;
    assert_eq!(outcome.examined, 1);
    assert_eq!(
        outcome.admitted, 0,
        "a session mike joined mid-conversation must be left alone"
    );
    assert_eq!(
        flow_capture_version(&handle.pool, &session_id).await?,
        None,
        "must keep returning NoAdmittedStart — mike cannot prove capture is complete"
    );

    db.cleanup().await?;
    Ok(())
}
