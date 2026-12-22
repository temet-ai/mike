use crate::store::models::RequestStatus;
use crate::store::persistence::capture_repo::CapturePersist as _;
use crate::store::persistence::id_resolvers::resolve_tool_use_id;
use crate::store::persistence::request_write::IdMode;
use crate::store::persistence::test_support as test_util;

#[tokio::test]
async fn resolve_tool_use_id_some_for_existing_none_for_missing() -> anyhow::Result<()> {
    let Some(db) = test_util::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let session_id = uuid::Uuid::new_v4().to_string();

    let missing = resolve_tool_use_id(&handle.pool, "toolu_does_not_exist").await?;
    assert!(missing.is_none(), "missing tool_id must resolve to None");

    let mut req = crate::store::tests::make_test_request(
        Some(crate::store::models::RequestId::from_raw(90_001)),
        &session_id,
    );
    req.status = RequestStatus::Complete;
    req.completed_at = Some(req.created_at);
    req.tool_calls = vec![crate::types::ToolCall {
        tool_id: "toolu_resolve_me_001".to_string(),
        name: "Bash".to_string(),
        input_json: String::new(),
        complete: true,
    }];
    handle
        .capture_rows()
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await?;

    let found = resolve_tool_use_id(&handle.pool, "toolu_resolve_me_001").await?;
    let found_id =
        found.ok_or_else(|| anyhow::anyhow!("seeded tool_use must resolve to Some(id)"))?;
    assert!(found_id > 0, "resolved tool_use id must be positive bigint");

    let db_id = sqlx::query_scalar!(
        "SELECT id FROM tools.uses WHERE wire_tool_use_id = $1",
        "toolu_resolve_me_001"
    )
    .fetch_one(&handle.pool)
    .await?;
    assert_eq!(db_id, found_id, "resolved id must match tool_uses PK");

    db.cleanup().await?;
    Ok(())
}
