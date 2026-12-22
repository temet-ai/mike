use crate::store::models::{InterceptedRequest, RequestId, RequestStatus};
use crate::store::persistence::capture_repo::CapturePersist as _;
use crate::store::persistence::{PersistHandle, request_write::IdMode, test_support};
use crate::types::ToolCall;

const PROMPT_HEADER: &str = "x-claude-code-prompt-id";

fn request(session: &str, id: u64, origin: &str, prompt: &str) -> InterceptedRequest {
    let mut req = crate::store::tests::make_test_request(Some(RequestId::from_raw(id)), session);
    req.turn_origin = origin.into();
    req.turn_type = "user_prompt".into();
    req.human_prompt = format!("Operator prompt {id}");
    req.request_headers = vec![(PROMPT_HEADER.to_string(), prompt.to_string())];
    req
}

fn workflow_agent(session: &str, id: u64, origin: &str, prompt: &str) -> InterceptedRequest {
    let mut req = request(session, id, origin, prompt);
    req.claude_code_agent_id = Some("a1f1f1f1f1f1f1f1f".to_string());
    req.tool_calls = vec![ToolCall {
        tool_id: format!("tu-wf-read-{id}"),
        name: "Read".to_string(),
        input_json: serde_json::json!({"file_path": "/tmp/x"}).to_string(),
        complete: true,
    }];
    req
}

async fn capture(handle: &PersistHandle, mut req: InterceptedRequest) -> anyhow::Result<()> {
    handle
        .capture_rows()
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await?;
    req.status = RequestStatus::Complete;
    req.completed_at = Some(chrono::Utc::now());
    handle.capture_rows().snapshot_request(&req).await?;
    Ok(())
}

async fn turns(handle: &PersistHandle, ids: &[i64]) -> anyhow::Result<Vec<Option<i64>>> {
    Ok(sqlx::query_scalar(
        "SELECT operator_turn_id FROM requests.requests WHERE id = ANY($1) ORDER BY id",
    )
    .bind(ids)
    .fetch_all(&handle.pool)
    .await?)
}

#[tokio::test]
async fn workflow_agent_outliving_its_turn_keeps_every_request_on_the_workflow_turn()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let session = uuid::Uuid::new_v4().to_string();

    let mut launching = request(&session, 639_001, "primary", "prompt-wf");
    launching.tool_calls = vec![ToolCall {
        tool_id: "tu-wf-639".to_string(),
        name: "Workflow".to_string(),
        input_json: serde_json::json!({"script": "export const meta = {}"}).to_string(),
        complete: true,
    }];
    capture(&handle, launching).await?;
    capture(
        &handle,
        request(&session, 639_002, "primary", "prompt-next"),
    )
    .await?;

    capture(
        &handle,
        workflow_agent(&session, 639_010, "workflow_subagent", "prompt-wf"),
    )
    .await?;
    capture(
        &handle,
        workflow_agent(&session, 639_011, "subagent", "prompt-wf"),
    )
    .await?;
    capture(
        &handle,
        workflow_agent(&session, 639_012, "subagent", "prompt-unknown"),
    )
    .await?;

    let primaries = turns(&handle, &[639_001, 639_002]).await?;
    assert_ne!(
        primaries[0], primaries[1],
        "the next prompt opened its own turn"
    );
    assert_eq!(
        turns(&handle, &[639_010, 639_011, 639_012]).await?,
        vec![primaries[0], primaries[0], None],
        "workflow agents stay on the Workflow call's turn; one no call names waits"
    );

    let calls: Option<i64> =
        sqlx::query_scalar("SELECT tool_call_count FROM memory.operator_turns WHERE id = $1")
            .bind(primaries[0])
            .fetch_one(&handle.pool)
            .await?;
    assert_eq!(
        calls,
        Some(3),
        "the Workflow call and the agent's two reads"
    );

    db.cleanup().await?;
    Ok(())
}
