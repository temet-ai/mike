use crate::store::models::{InterceptedRequest, RequestId, ToolResult};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::capture_repo::CapturePersist as _;
use crate::store::persistence::request_write::IdMode;
use crate::store::persistence::test_support;
use crate::types::ToolCall;

const AGENTS: [(&str, &str); 3] = [
    ("tu-pair-a", "a0000000000000a01"),
    ("tu-pair-b", "a0000000000000b02"),
    ("tu-pair-c", "a0000000000000c03"),
];

fn agent_call(tool_id: &str) -> ToolCall {
    ToolCall {
        tool_id: tool_id.to_string(),
        name: "Agent".to_string(),
        input_json: serde_json::json!({"subagent_type": "general-purpose"}).to_string(),
        complete: true,
    }
}

pub fn launched(tool_use_id: &str, agent_id: &str) -> ToolResult {
    use sha2::Digest as _;
    let content = serde_json::json!([{
        "type": "text",
        "text": format!("Async agent launched successfully.\nagentId: {agent_id} (internal ID)")
    }]);
    let bytes = content.to_string().into_bytes();
    ToolResult {
        tool_use_id: tool_use_id.to_string(),
        is_error: false,
        content_sha256: hex::encode(sha2::Sha256::digest(&bytes)),
        content_bytes: bytes.len() as u64,
        content,
    }
}

fn worker(raw_id: u64, session: &str, agent_id: &str) -> InterceptedRequest {
    let mut req =
        crate::store::tests::make_test_request(Some(RequestId::from_raw(raw_id)), session);
    req.turn_origin = "subagent".to_string();
    req.claude_code_agent_id = Some(agent_id.to_string());
    req
}

async fn insert(handle: &PersistHandle, req: &InterceptedRequest) -> anyhow::Result<()> {
    handle
        .capture_rows()
        .insert_request_initial(req, false, IdMode::Ensure)
        .await?;
    Ok(())
}

async fn dispatch_wire_ids_of_workers(
    handle: &PersistHandle,
    session: &str,
) -> anyhow::Result<Vec<(String, Option<String>, Option<i64>)>> {
    Ok(sqlx::query_as(
        "SELECT r.claude_code_agent_id, u.wire_tool_use_id, u.request_id
           FROM requests.requests r
           JOIN sessions.sessions s ON s.id = r.session_id
           LEFT JOIN agents.instances i ON i.id = r.agent_instance_id
           LEFT JOIN agents.dispatches d ON d.id = i.dispatch_id
           LEFT JOIN tools.uses u ON u.id = d.tool_use_id
          WHERE s.session_uuid = $1::text::uuid
            AND r.claude_code_agent_id IS NOT NULL
          ORDER BY r.id",
    )
    .bind(session)
    .fetch_all(handle.pool())
    .await?)
}

#[tokio::test]
async fn create_instances_for_dispatches_several_agents_pairs_each_with_its_own_dispatch()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let session = uuid::Uuid::new_v4().to_string();

    let mut orchestrator =
        crate::store::tests::make_test_request(Some(RequestId::from_raw(636_001)), &session);
    orchestrator.turn_origin = "primary_first".to_string();
    orchestrator.tool_calls = AGENTS.iter().map(|(tool, _)| agent_call(tool)).collect();
    handle
        .capture_rows()
        .insert_request_initial(&orchestrator, true, IdMode::Ensure)
        .await?;
    handle.create_instances_for_dispatches(&session).await?;

    insert(&handle, &worker(636_010, &session, AGENTS[1].1)).await?;
    insert(&handle, &worker(636_011, &session, AGENTS[0].1)).await?;
    insert(&handle, &worker(636_012, &session, AGENTS[1].1)).await?;

    let mut results =
        crate::store::tests::make_test_request(Some(RequestId::from_raw(636_002)), &session);
    results.tool_results_in_body = AGENTS
        .iter()
        .map(|(tool, agent)| launched(tool, agent))
        .collect();
    insert(&handle, &results).await?;
    handle.create_instances_for_dispatches(&session).await?;

    insert(&handle, &worker(636_013, &session, AGENTS[2].1)).await?;
    insert(&handle, &worker(636_014, &session, AGENTS[0].1)).await?;
    handle.create_instances_for_dispatches(&session).await?;

    let rows = dispatch_wire_ids_of_workers(&handle, &session).await?;
    assert_eq!(rows.len(), 5);
    for (agent_id, wire_id, dispatch_request) in rows {
        let own_tool = AGENTS
            .iter()
            .find(|(_, agent)| *agent == agent_id)
            .map(|(tool, _)| tool.to_string());
        assert_eq!(
            wire_id, own_tool,
            "agent {agent_id} must point at its own dispatch"
        );
        assert_eq!(dispatch_request, Some(636_001));
    }

    let stand_ins: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM agents.instances i
           JOIN sessions.sessions s ON s.id = i.session_id
          WHERE s.session_uuid = $1::text::uuid AND i.first_request_id IS NULL",
    )
    .bind(&session)
    .fetch_one(handle.pool())
    .await?;
    assert_eq!(
        stand_ins, 0,
        "a dispatch with no worker request yet gets no stand-in instance"
    );

    db.cleanup().await?;
    Ok(())
}
