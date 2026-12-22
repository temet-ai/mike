use crate::store::models::InterceptedRequest;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::capture_repo::CapturePersist as _;
use crate::store::persistence::rehydrate::PROMPT_ROSTER_LIMIT;
use crate::store::persistence::request_write::IdMode;
use crate::store::persistence::test_support as test_util;

use crate::store::models::RequestStatus;

async fn snapshot_via_handle(
    handle: &PersistHandle,
    session_id: &str,
    memory_id: u64,
    body_marker: &str,
    configure: impl FnOnce(&mut InterceptedRequest),
) -> anyhow::Result<()> {
    let mut req = crate::store::tests::make_test_request(
        Some(crate::store::models::RequestId::from_raw(memory_id)),
        session_id,
    );
    req.status = RequestStatus::Complete;
    req.request_body = Some(bytes::Bytes::from(format!("req-body-{body_marker}")));
    req.response_body = Some(bytes::Bytes::from(format!("resp-body-{body_marker}")));
    req.completed_at = Some(req.created_at);
    configure(&mut req);
    handle
        .capture_rows()
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await?;
    handle.capture_rows().snapshot_request(&req).await?;
    Ok(())
}

fn make_test_prompt_sha256() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

#[tokio::test]
async fn fetch_session_prompt_roster_returns_all_rows_below_limit() -> anyhow::Result<()> {
    let Some(db) = test_util::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;

    let session_id = uuid::Uuid::new_v4().to_string();
    let base = chrono::Utc::now();
    let blocks = serde_json::json!([{ "type": "text", "text": "below-limit" }]);

    let mut expected_shas: Vec<String> = Vec::with_capacity(5);
    for i in 0..5u64 {
        let sha = make_test_prompt_sha256();
        expected_shas.push(sha.clone());
        let created = base + chrono::Duration::milliseconds(i as i64 * 5);
        let blocks = blocks.clone();
        snapshot_via_handle(&handle, &session_id, 70_000 + i, "rb", move |req| {
            req.created_at = created;
            req.completed_at = Some(created);
            req.system_prompt.prompt_sha256 = Some(sha);
            req.system_prompt.blocks = Some(blocks);
        })
        .await?;
    }

    let session_db_id = handle
        .resolve_session_db_id(&session_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("session must exist after snapshots"))?;
    let (rows, truncated) = handle.fetch_session_prompt_roster(session_db_id).await?;
    assert!(
        !truncated,
        "5 distinct shas must NOT trigger the truncation flag"
    );
    assert_eq!(
        rows.len(),
        5,
        "all 5 distinct shas must appear in the roster"
    );
    let returned_shas: Vec<String> = rows.iter().map(|r| r.prompt_sha256.clone()).collect();
    assert_eq!(
        returned_shas, expected_shas,
        "rows must come back in first_request_id ASC order — the order they were seeded"
    );
    for row in &rows {
        assert_eq!(row.occurrence_count, 1, "each sha was seeded exactly once");
        assert!(
            row.composition_id.is_none(),
            "no composition was registered, so composition_id must be NULL"
        );
        assert!(
            row.label.is_none(),
            "no composition was registered, so label must be NULL"
        );
    }

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn fetch_session_prompt_roster_caps_at_limit_and_flags_truncation() -> anyhow::Result<()> {
    let Some(db) = test_util::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;

    let session_id = uuid::Uuid::new_v4().to_string();
    let base = chrono::Utc::now();
    let blocks = serde_json::json!([{ "type": "text", "text": "over-limit" }]);

    let total = PROMPT_ROSTER_LIMIT + 1;
    let mut seeded_shas: Vec<String> = Vec::with_capacity(total);
    for i in 0..total {
        let sha = make_test_prompt_sha256();
        seeded_shas.push(sha.clone());
        let created = base + chrono::Duration::milliseconds(i as i64);
        let blocks = blocks.clone();
        snapshot_via_handle(&handle, &session_id, 80_000 + i as u64, "rc", move |req| {
            req.created_at = created;
            req.completed_at = Some(created);
            req.system_prompt.prompt_sha256 = Some(sha);
            req.system_prompt.blocks = Some(blocks);
        })
        .await?;
    }

    let session_db_id = handle
        .resolve_session_db_id(&session_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("session must exist after snapshots"))?;
    let (rows, truncated) = handle.fetch_session_prompt_roster(session_db_id).await?;
    assert!(
        truncated,
        "{total} distinct shas (cap + 1) MUST set the truncation flag"
    );
    assert_eq!(
        rows.len(),
        PROMPT_ROSTER_LIMIT,
        "rows must be capped to PROMPT_ROSTER_LIMIT exactly — never more, never fewer"
    );
    let returned_shas: Vec<String> = rows.iter().map(|r| r.prompt_sha256.clone()).collect();
    assert_eq!(
        returned_shas,
        seeded_shas[..PROMPT_ROSTER_LIMIT].to_vec(),
        "the cap must keep the FIRST PROMPT_ROSTER_LIMIT shas in chronological order"
    );

    db.cleanup().await?;
    Ok(())
}
