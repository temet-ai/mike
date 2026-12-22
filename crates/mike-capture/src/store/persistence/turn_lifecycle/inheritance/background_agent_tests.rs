use crate::cross_crate_tests::dispatch_instances_pairing_tests::launched;
use crate::store::models::{InterceptedRequest, RequestId, RequestStatus};
use crate::store::persistence::capture_repo::CapturePersist as _;
use crate::store::persistence::{PersistHandle, request_write::IdMode, test_support};
use crate::types::ToolCall;

const AGENT: &str = "a0b0c0d0e0f0a0b0c";

fn call(tool_id: &str, name: &str) -> ToolCall {
    ToolCall {
        tool_id: tool_id.to_string(),
        name: name.to_string(),
        input_json: serde_json::json!({"subagent_type": "general-purpose"}).to_string(),
        complete: true,
    }
}

fn primary(session: &str, id: u64) -> InterceptedRequest {
    let mut req = crate::store::tests::make_test_request(Some(RequestId::from_raw(id)), session);
    req.turn_origin = "primary".into();
    req.turn_type = "user_prompt".into();
    req.human_prompt = format!("Operator prompt {id}");
    req
}

fn worker(session: &str, id: u64, agent: Option<&str>) -> InterceptedRequest {
    let mut req = crate::store::tests::make_test_request(Some(RequestId::from_raw(id)), session);
    req.turn_origin = "subagent".into();
    req.claude_code_agent_id = agent.map(str::to_string);
    req.tool_calls = vec![call(&format!("tu-read-{id}"), "Read")];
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

async fn turn(handle: &PersistHandle, id: u64) -> anyhow::Result<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT operator_turn_id FROM requests.requests WHERE id = $1")
            .bind(id as i64)
            .fetch_one(&handle.pool)
            .await?,
    )
}

#[tokio::test]
async fn background_agent_outliving_its_turn_keeps_every_request_on_the_dispatching_turn()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let session = uuid::Uuid::new_v4().to_string();

    let mut dispatching = primary(&session, 637_001);
    dispatching.tool_calls = vec![call("tu-bg-637", "Agent")];
    capture(&handle, dispatching).await?;
    let dispatching_turn = turn(&handle, 637_001).await?;
    assert!(dispatching_turn.is_some());

    capture(&handle, worker(&session, 637_010, Some(AGENT))).await?;
    assert_eq!(
        turn(&handle, 637_010).await?,
        None,
        "a worker waits for its dispatch instead of taking the open turn"
    );

    let mut launch_result = primary(&session, 637_002);
    launch_result.tool_results_in_body = vec![launched("tu-bg-637", AGENT)];
    capture(&handle, launch_result).await?;
    assert_eq!(turn(&handle, 637_010).await?, dispatching_turn);

    capture(&handle, primary(&session, 637_003)).await?;
    let later_turn = turn(&handle, 637_003).await?;
    assert_ne!(later_turn, dispatching_turn);

    capture(&handle, worker(&session, 637_011, Some(AGENT))).await?;
    capture(&handle, worker(&session, 637_012, Some(AGENT))).await?;
    capture(&handle, worker(&session, 637_013, None)).await?;

    assert_eq!(turn(&handle, 637_011).await?, dispatching_turn);
    assert_eq!(turn(&handle, 637_012).await?, dispatching_turn);
    assert_eq!(
        turn(&handle, 637_013).await?,
        later_turn,
        "a worker with no agent id still takes the turn open at its time"
    );

    let (calls, later_members): (Option<i64>, i64) = sqlx::query_as(
        "SELECT t.tool_call_count,
                (SELECT count(*) FROM requests.requests r WHERE r.operator_turn_id = $2)
           FROM memory.operator_turns t WHERE t.id = $1",
    )
    .bind(dispatching_turn)
    .bind(later_turn)
    .fetch_one(&handle.pool)
    .await?;
    assert_eq!(calls, Some(4), "the Agent call and the agent's three reads");
    assert_eq!(
        later_members, 2,
        "the later turn holds its prompt and the id-less worker"
    );

    db.cleanup().await?;
    Ok(())
}

fn label_call(session: &str, id: u64, agent: Option<&str>) -> InterceptedRequest {
    let mut req = crate::store::tests::make_test_request(Some(RequestId::from_raw(id)), session);
    req.turn_origin = "agent_label_sidecar".into();
    req.claude_code_agent_id = agent.map(str::to_string);
    req
}

#[tokio::test]
async fn agent_label_side_call_takes_the_turn_that_started_its_agent() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let session = uuid::Uuid::new_v4().to_string();

    let mut dispatching = primary(&session, 638_001);
    dispatching.tool_calls = vec![call("tu-label-637", "Agent")];
    capture(&handle, dispatching).await?;
    let dispatching_turn = turn(&handle, 638_001).await?;

    capture(&handle, label_call(&session, 638_010, Some(AGENT))).await?;
    assert_eq!(
        turn(&handle, 638_010).await?,
        None,
        "a label call waits for its agent's dispatch instead of taking the open turn"
    );
    let mut launch_result = primary(&session, 638_002);
    launch_result.tool_results_in_body = vec![launched("tu-label-637", AGENT)];
    capture(&handle, launch_result).await?;
    assert_eq!(turn(&handle, 638_010).await?, dispatching_turn);

    capture(&handle, primary(&session, 638_003)).await?;
    let later_turn = turn(&handle, 638_003).await?;
    capture(&handle, label_call(&session, 638_011, Some(AGENT))).await?;
    capture(&handle, label_call(&session, 638_012, None)).await?;
    assert_eq!(
        turn(&handle, 638_011).await?,
        dispatching_turn,
        "a label call made after a later turn opened stays on its agent's turn"
    );
    assert_eq!(
        turn(&handle, 638_012).await?,
        later_turn,
        "a side call with no agent id takes the turn open at its time"
    );

    db.cleanup().await?;
    Ok(())
}

async fn spawned_by(handle: &PersistHandle, spawn_request: u64, child: &str) -> anyhow::Result<()> {
    let content = serde_json::json!([{"type": "text", "text":
        serde_json::json!({"launch": {"session": child}}).to_string()}]);
    sqlx::query(
        "WITH tool AS (
            INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, session_id)
            SELECT 'spawn-637', id, 0, 'mcp__mike__spawn_session', session_id
            FROM requests.requests WHERE id = $1 RETURNING id, session_id
        ) INSERT INTO tools.results (tool_use_id, request_id, ord, is_error, content, content_sha256, content_bytes, session_id)
          SELECT id, $1, 0, false, $2, 'test-sha', 1, session_id FROM tool",
    )
    .bind(spawn_request as i64)
    .bind(content)
    .execute(&handle.pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn agent_in_a_spawned_session_takes_its_own_sessions_dispatching_turn() -> anyhow::Result<()>
{
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let (parent, child) = (
        uuid::Uuid::new_v4().to_string(),
        uuid::Uuid::new_v4().to_string(),
    );
    capture(&handle, primary(&parent, 639_001)).await?;
    spawned_by(&handle, 639_001, &child).await?;

    let mut dispatching = primary(&child, 639_010);
    dispatching.tool_calls = vec![call("tu-spawned-637", "Agent")];
    capture(&handle, dispatching).await?;
    let dispatching_turn = turn(&handle, 639_010).await?;
    let mut launch_result = primary(&child, 639_011);
    launch_result.tool_results_in_body = vec![launched("tu-spawned-637", AGENT)];
    capture(&handle, launch_result).await?;
    capture(&handle, worker(&child, 639_020, Some(AGENT))).await?;
    capture(&handle, label_call(&child, 639_021, Some(AGENT))).await?;

    assert!(dispatching_turn.is_some());
    assert_eq!(
        turn(&handle, 639_020).await?,
        dispatching_turn,
        "the spawning call in the other session neither gives a turn nor blocks the agent's own"
    );
    assert_eq!(turn(&handle, 639_021).await?, dispatching_turn);

    db.cleanup().await?;
    Ok(())
}
