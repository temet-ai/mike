use super::StreamBlockRow;
use crate::store::models::RequestId;
use crate::store::persistence::request_write::IdMode;
use crate::store::persistence::test_support as test_util;
use crate::store::persistence::{PersistError, PersistHandle};

const NO_SUCH_REQUEST: i64 = 9_000_000_001;

fn block(request_id: i64) -> StreamBlockRow<'static> {
    StreamBlockRow {
        request_id,
        seq_ord: 0,
        block_type: "text",
        content: "hello",
        signature: None,
        wire_tool_use_id: None,
        content_sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
    }
}

fn tool_call(tool_id: &str) -> crate::types::ToolCall {
    crate::types::ToolCall {
        tool_id: tool_id.to_string(),
        name: "Read".to_string(),
        input_json: r#"{"file_path":"/tmp/a"}"#.to_string(),
        complete: true,
    }
}

async fn stored_request(handle: &PersistHandle, raw_id: u64) -> anyhow::Result<i64> {
    let session_id = uuid::Uuid::new_v4().to_string();
    let req =
        crate::store::tests::make_test_request(Some(RequestId::from_raw(raw_id)), &session_id);
    handle
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await?;
    Ok(req.id.as_u64() as i64)
}

#[tokio::test]
async fn stream_block_without_parent_request_is_an_error() -> anyhow::Result<()> {
    let Some(db) = test_util::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;

    let missing = handle.insert_stream_block_row(block(NO_SUCH_REQUEST)).await;
    anyhow::ensure!(
        matches!(missing, Err(PersistError::RequestNotFound(NO_SUCH_REQUEST))),
        "a block with no parent request must fail so the caller buffers it: {missing:?}"
    );

    let request_id = stored_request(&handle, 71_001).await?;
    handle.insert_stream_block_row(block(request_id)).await?;
    handle.insert_stream_block_row(block(request_id)).await?;

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn tool_use_without_parent_request_is_an_error() -> anyhow::Result<()> {
    let Some(db) = test_util::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let now = chrono::Utc::now();

    let missing = handle
        .insert_tool_use_row(NO_SUCH_REQUEST, now, 0, &tool_call("toolu_orphan"))
        .await;
    anyhow::ensure!(
        matches!(missing, Err(PersistError::RequestNotFound(NO_SUCH_REQUEST))),
        "a tool use with no parent request must fail so the terminal write retries it: {missing:?}"
    );

    let request_id = stored_request(&handle, 71_002).await?;
    let call = tool_call("toolu_kept");
    handle
        .insert_tool_use_row(request_id, now, 0, &call)
        .await?;
    handle
        .insert_tool_use_row(request_id, now, 0, &call)
        .await?;

    db.cleanup().await?;
    Ok(())
}
