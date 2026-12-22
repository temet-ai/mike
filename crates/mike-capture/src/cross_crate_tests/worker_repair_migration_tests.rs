use crate::store::models::{InterceptedRequest, RequestId, RequestStatus};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::capture_repo::CapturePersist as _;
use crate::store::persistence::request_write::IdMode;
use crate::store::persistence::test_support;
use crate::types::ToolCall;

const REPAIRS: [&str; 4] = [
    include_str!(
        "../../../mike-base/src/store/persistence/migrations/20261205060202_repair_instance_dispatch_pairs.sql"
    ),
    include_str!(
        "../../../mike-base/src/store/persistence/migrations/20261205060203_repair_session_prompt_instance_agents.sql"
    ),
    include_str!(
        "../../../mike-base/src/store/persistence/migrations/20261205060302_repair_worker_request_turns.sql"
    ),
    include_str!(
        "../../../mike-base/src/store/persistence/migrations/20261205060303_refresh_repaired_worker_turns.sql"
    ),
];

const PROMPT_HEADER: &str = "x-claude-code-prompt-id";
const WORKFLOW_PROMPT: &str = "prompt-fix-workflow";
const WORKFLOW_AGENT_REQUEST: u64 = 638_020;
const WORKFLOW_AGENT: &str = "afixwf00000000001";

const AGENTS: [(&str, &str, u64); 3] = [
    ("tu-fix-a", "afix0000000000a01", 638_010),
    ("tu-fix-b", "afix0000000000b02", 638_011),
    ("tu-fix-c", "afix0000000000c03", 638_012),
];

fn call(tool_id: &str, name: &str) -> ToolCall {
    ToolCall {
        tool_id: tool_id.to_string(),
        name: name.to_string(),
        input_json: serde_json::json!({"subagent_type": "general-purpose"}).to_string(),
        complete: true,
    }
}

fn request(session: &str, id: u64, origin: &str) -> InterceptedRequest {
    let mut req = crate::store::tests::make_test_request(Some(RequestId::from_raw(id)), session);
    req.turn_origin = origin.into();
    req.human_prompt = format!("Operator prompt {id}");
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

async fn turn_of(handle: &PersistHandle, id: u64) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT operator_turn_id FROM requests.requests WHERE id = $1")
            .bind(id as i64)
            .fetch_one(&handle.pool)
            .await?,
    )
}

async fn seed_capture(handle: &PersistHandle, session: &str) -> anyhow::Result<(i64, i64)> {
    let mut dispatching = request(session, 638_001, "primary");
    dispatching.tool_calls = AGENTS
        .iter()
        .map(|(tool, _, _)| call(tool, "Agent"))
        .collect();
    capture(handle, dispatching).await?;
    for (_, agent, id) in AGENTS {
        let mut worker = request(session, id, "subagent");
        worker.claude_code_agent_id = Some(agent.to_string());
        worker.tool_calls = vec![call(&format!("tu-read-{id}"), "Read")];
        capture(handle, worker).await?;
    }
    let mut launching = request(session, 638_002, "primary");
    launching.request_headers = vec![(PROMPT_HEADER.into(), WORKFLOW_PROMPT.into())];
    launching.tool_calls = vec![call("tu-fix-workflow", "Workflow")];
    capture(handle, launching).await?;
    let mut workflow_agent = request(session, WORKFLOW_AGENT_REQUEST, "workflow_subagent");
    workflow_agent.request_headers = vec![(PROMPT_HEADER.into(), WORKFLOW_PROMPT.into())];
    workflow_agent.claude_code_agent_id = Some(WORKFLOW_AGENT.to_string());
    workflow_agent.tool_calls = vec![call("tu-read-workflow-agent", "Read")];
    capture(handle, workflow_agent).await?;
    capture(handle, request(session, 638_003, "primary")).await?;
    Ok((
        turn_of(handle, 638_001).await?,
        turn_of(handle, 638_002).await?,
    ))
}

async fn mispair(handle: &PersistHandle, session: &str, later_turn: i64) -> anyhow::Result<()> {
    let tools: Vec<&str> = AGENTS.iter().map(|(tool, _, _)| *tool).collect();
    let agents: Vec<&str> = AGENTS.iter().map(|(_, agent, _)| *agent).collect();
    sqlx::query(
        "UPDATE agents.dispatches d SET worker_producer_id = v.agent
           FROM tools.uses u, unnest($1::text[], $2::text[]) AS v(tool, agent)
          WHERE u.id = d.tool_use_id AND u.wire_tool_use_id = v.tool",
    )
    .bind(&tools)
    .bind(&agents)
    .execute(&handle.pool)
    .await?;
    sqlx::query(
        "WITH ranked AS (
             SELECT d.id, row_number() OVER (ORDER BY d.id) AS n
               FROM agents.dispatches d JOIN tools.uses u ON u.id = d.tool_use_id
              WHERE u.wire_tool_use_id LIKE 'tu-fix-%'
         ), workers AS (
             SELECT i.id, row_number() OVER (ORDER BY i.id) AS n
               FROM agents.instances i JOIN sessions.sessions s ON s.id = i.session_id
              WHERE s.session_uuid = $1::text::uuid
         ), stand_in AS (
             INSERT INTO agents.instances (session_id, dispatch_id)
             SELECT s.id, ranked.id FROM sessions.sessions s, ranked
              WHERE s.session_uuid = $1::text::uuid AND ranked.n = 1
         )
         UPDATE agents.instances i SET dispatch_id = ranked.id
           FROM workers JOIN ranked ON ranked.n = workers.n + 1
          WHERE i.id = workers.id",
    )
    .bind(session)
    .execute(&handle.pool)
    .await?;
    let workers: Vec<i64> = AGENTS.iter().map(|(_, _, id)| *id as i64).collect();
    sqlx::query("UPDATE requests.requests SET operator_turn_id = $1 WHERE id = ANY($2)")
        .bind(later_turn)
        .bind(&workers)
        .execute(&handle.pool)
        .await?;
    sqlx::query(
        "UPDATE requests.requests SET operator_turn_id = (
             SELECT operator_turn_id FROM requests.requests WHERE id = $2
         ) WHERE id = $1",
    )
    .bind(WORKFLOW_AGENT_REQUEST as i64)
    .bind(638_003_i64)
    .execute(&handle.pool)
    .await?;
    sqlx::query("UPDATE memory.operator_turns SET tool_call_count = 3 WHERE id = $1")
        .bind(later_turn)
        .execute(&handle.pool)
        .await?;
    Ok(())
}

async fn run_repairs(handle: &PersistHandle) -> anyhow::Result<()> {
    let mut conn = handle.pool.acquire().await?;
    for sql in REPAIRS {
        let mut tx = sqlx::Acquire::begin(&mut *conn).await?;
        sqlx::raw_sql(sql).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    Ok(())
}

async fn pairing(
    handle: &PersistHandle,
    session: &str,
) -> anyhow::Result<Vec<(Option<String>, Option<String>)>> {
    Ok(sqlx::query_as(
        "SELECT fr.claude_code_agent_id, d.worker_producer_id
           FROM agents.instances i
           JOIN sessions.sessions s ON s.id = i.session_id
           LEFT JOIN requests.requests fr ON fr.id = i.first_request_id
           LEFT JOIN agents.dispatches d ON d.id = i.dispatch_id
          WHERE s.session_uuid = $1::text::uuid
            AND fr.claude_code_agent_id IS DISTINCT FROM $2
          ORDER BY i.id",
    )
    .bind(session)
    .bind(WORKFLOW_AGENT)
    .fetch_all(&handle.pool)
    .await?)
}

#[tokio::test]
async fn repair_migrations_mispaired_session_pairs_instances_and_moves_turns_back()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let session = uuid::Uuid::new_v4().to_string();
    let (dispatching_turn, later_turn) = seed_capture(&handle, &session).await?;
    mispair(&handle, &session, later_turn).await?;

    let before = pairing(&handle, &session).await?;
    assert_eq!(before.len(), 4);
    assert!(before.iter().any(|(agent, producer)| agent != producer));

    run_repairs(&handle).await?;

    let after = pairing(&handle, &session).await?;
    assert_eq!(
        after.len(),
        3,
        "the stand-in that lost its dispatch is gone"
    );
    for (agent, producer) in &after {
        assert!(agent.is_some());
        assert_eq!(
            agent, producer,
            "each instance holds its own agent's dispatch"
        );
    }
    let mut worker_ids: Vec<i64> = AGENTS.iter().map(|(_, _, id)| *id as i64).collect();
    worker_ids.push(WORKFLOW_AGENT_REQUEST as i64);
    let worker_turns: Vec<Option<i64>> = sqlx::query_scalar(
        "SELECT operator_turn_id FROM requests.requests WHERE id = ANY($1) ORDER BY id",
    )
    .bind(&worker_ids)
    .fetch_all(&handle.pool)
    .await?;
    assert_eq!(
        worker_turns,
        vec![
            Some(dispatching_turn),
            Some(dispatching_turn),
            Some(dispatching_turn),
            Some(later_turn)
        ]
    );
    let counts: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT id, tool_call_count FROM memory.operator_turns WHERE id = ANY($1) ORDER BY id",
    )
    .bind(vec![dispatching_turn, later_turn])
    .fetch_all(&handle.pool)
    .await?;
    assert_eq!(
        counts,
        vec![(dispatching_turn, Some(6)), (later_turn, Some(2))]
    );

    db.cleanup().await?;
    Ok(())
}
