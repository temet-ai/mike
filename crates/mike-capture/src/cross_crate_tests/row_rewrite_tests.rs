use std::sync::Arc;

use tokio::sync::RwLock;

use super::dispatch_instances_pairing_tests::launched;
use crate::store::RequestStore;
use crate::store::models::{InterceptedRequest, RequestId, RequestStatus};
use crate::store::persistence::capture_repo::install_request_writer;
use crate::store::persistence::operator_turns::aggregates::materialize_turn_aggregates;
use crate::store::persistence::request_lifecycle_close::AbortCause;
use crate::store::persistence::{PersistHandle, test_support};
use crate::store::tests::{make_test_request, small_policy};
use crate::store::updater::block_writer::{BlockAccumulator, BlockKind, BlockWriteTarget};
use crate::types::ToolCall;

const AGENT: &str = "a7520a7520a7520a7";

struct Fixture {
    handle: PersistHandle,
    store: Arc<RwLock<RequestStore>>,
    db: test_support::TestDbHandle,
}

async fn fixture() -> anyhow::Result<Option<Fixture>> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(None);
    };
    let handle = db.persist().await?;
    count_row_writes(&handle).await?;
    let mut store = RequestStore::new(small_policy(50));
    install_request_writer(&handle);
    store.set_persist(handle.clone());
    Ok(Some(Fixture {
        handle,
        store: Arc::new(RwLock::new(store)),
        db,
    }))
}

async fn count_row_writes(handle: &PersistHandle) -> anyhow::Result<()> {
    sqlx::raw_sql(
        "CREATE TABLE public.row_writes (
             tbl text NOT NULL, op text NOT NULL, row_id bigint NOT NULL, status text
         );
         CREATE FUNCTION public.count_row_write() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             INSERT INTO public.row_writes
             SELECT TG_TABLE_SCHEMA || '.' || TG_TABLE_NAME, TG_OP, NEW.id,
                    CASE WHEN TG_TABLE_NAME = 'requests'
                         THEN (SELECT code FROM requests.statuses WHERE id = (to_jsonb(NEW)->>'status_id')::int)
                    END;
             RETURN NULL;
         END $$;
         CREATE TRIGGER count_request_writes AFTER INSERT OR UPDATE ON requests.requests
         FOR EACH ROW EXECUTE FUNCTION public.count_row_write();
         CREATE TRIGGER count_turn_writes AFTER UPDATE ON memory.operator_turns
         FOR EACH ROW EXECUTE FUNCTION public.count_row_write();",
    )
    .execute(&handle.pool)
    .await?;
    Ok(())
}

async fn writes(handle: &PersistHandle, table: &str, op: &str, id: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM public.row_writes WHERE tbl = $1 AND op = $2 AND row_id = $3",
    )
    .bind(table)
    .bind(op)
    .bind(id)
    .fetch_one(&handle.pool)
    .await?)
}

async fn inserted_statuses(handle: &PersistHandle, id: RequestId) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT status FROM public.row_writes
          WHERE tbl = 'requests.requests' AND op = 'INSERT' AND row_id = $1",
    )
    .bind(row(id))
    .fetch_all(&handle.pool)
    .await?)
}

fn row(id: RequestId) -> i64 {
    id.as_u64() as i64
}

async fn assert_written_once(handle: &PersistHandle, id: RequestId) -> anyhow::Result<()> {
    assert_eq!(
        writes(handle, "requests.requests", "INSERT", row(id)).await?,
        1,
        "request {id} is inserted once"
    );
    assert_eq!(
        writes(handle, "requests.requests", "UPDATE", row(id)).await?,
        0,
        "request {id} is never updated"
    );
    Ok(())
}

async fn row_exists(handle: &PersistHandle, id: RequestId) -> anyhow::Result<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM requests.requests WHERE id = $1)")
            .bind(row(id))
            .fetch_one(&handle.pool)
            .await?,
    )
}

fn primary(session: &str, prompt: &str) -> InterceptedRequest {
    let mut req = make_test_request(None, session);
    req.turn_origin = "primary".into();
    req.turn_type = "user_prompt".into();
    req.human_prompt = prompt.into();
    req.last_user_message = prompt.into();
    req.is_streaming = true;
    req.status = RequestStatus::Pending;
    req
}

fn worker(session: &str, messages: usize) -> InterceptedRequest {
    let mut req = make_test_request(None, session);
    req.turn_origin = "subagent".into();
    req.turn_type = "user_prompt".into();
    req.claude_code_agent_id = Some(AGENT.into());
    req.human_prompt = "Look up the callers".into();
    req.last_user_message = "Look up the callers".into();
    req.is_streaming = true;
    req.status = RequestStatus::Pending;
    let turns: Vec<serde_json::Value> = (0..messages)
        .map(|n| {
            let role = if n % 2 == 0 { "user" } else { "assistant" };
            serde_json::json!({"role": role, "content": format!("message {n}")})
        })
        .collect();
    req.message_count = messages;
    req.request_body = Some(bytes::Bytes::from(
        serde_json::json!({"model": "claude-sonnet-4-20250514", "max_tokens": 1024, "messages": turns})
            .to_string(),
    ));
    req
}

async fn open(fx: &Fixture, mut req: InterceptedRequest) -> RequestId {
    let is_new = fx.store.read().await.session_is_new(&req.session_id);
    let id = RequestStore::capture_request_stub(&fx.store, &mut req, is_new).await;
    fx.store.write().await.insert(req);
    id
}

async fn stream_text(fx: &Fixture, id: RequestId, chunks: &[&str]) {
    let target = BlockWriteTarget {
        persist: &None,
        store: &fx.store,
        request_id: id,
    };
    let mut blocks = BlockAccumulator::default();
    for chunk in chunks {
        blocks.switch_to(BlockKind::Thinking, &target).await;
        blocks.push_text("thinking about it");
        blocks.switch_to(BlockKind::Text, &target).await;
        blocks.push_text(chunk);
    }
    blocks.flush(&target).await;
    let count = blocks.next_seq_ord;
    fx.store.write().await.update(&id, |req| {
        req.expected_stream_block_count = count;
    });
}

async fn complete(fx: &Fixture, id: RequestId) {
    fx.store.write().await.update(&id, |req| {
        req.status = RequestStatus::Complete;
        req.completed_at = Some(chrono::Utc::now());
    });
    RequestStore::snapshot_terminal(&fx.store, id).await;
}

async fn capture(fx: &Fixture, req: InterceptedRequest) -> RequestId {
    let id = open(fx, req).await;
    stream_text(fx, id, &["done"]).await;
    complete(fx, id).await;
    id
}

#[derive(Debug, sqlx::FromRow)]
struct Columns {
    operator_turn_id: Option<i64>,
    agent_instance_id: Option<i64>,
    request_number: Option<i64>,
    predecessor_request_id: Option<i64>,
}

async fn columns(handle: &PersistHandle, id: RequestId) -> anyhow::Result<Columns> {
    Ok(sqlx::query_as(
        "SELECT operator_turn_id, agent_instance_id, request_number, predecessor_request_id
           FROM requests.requests WHERE id = $1",
    )
    .bind(row(id))
    .fetch_one(&handle.pool)
    .await?)
}

#[tokio::test]
async fn main_lane_request_opening_a_turn_is_inserted_once_and_never_updated() -> anyhow::Result<()>
{
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let session = uuid::Uuid::new_v4().to_string();
    let id = open(&fx, primary(&session, "Implement the requested change")).await;
    stream_text(&fx, id, &["first part", "second part"]).await;
    assert!(
        !row_exists(&fx.handle, id).await?,
        "an in-flight request has no row"
    );

    complete(&fx, id).await;

    assert_written_once(&fx.handle, id).await?;
    assert_eq!(inserted_statuses(&fx.handle, id).await?, vec!["complete"]);
    let cols = columns(&fx.handle, id).await?;
    let Some(turn_id) = cols.operator_turn_id else {
        anyhow::bail!("the operator request opened no turn");
    };
    assert_eq!(cols.request_number, Some(1));
    let start: i64 =
        sqlx::query_scalar("SELECT start_request_id FROM memory.operator_turns WHERE id = $1")
            .bind(turn_id)
            .fetch_one(&fx.handle.pool)
            .await?;
    assert_eq!(start, row(id));
    let blocks: i64 =
        sqlx::query_scalar("SELECT count(*) FROM responses.stream_blocks WHERE request_id = $1")
            .bind(row(id))
            .fetch_one(&fx.handle.pool)
            .await?;
    assert_eq!(blocks, 4);
    fx.db.cleanup().await
}

#[tokio::test]
async fn subagent_request_with_inline_instance_and_inherited_turn_is_inserted_once()
-> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let session = uuid::Uuid::new_v4().to_string();
    let mut dispatching = primary(&session, "Review the change with an agent");
    dispatching.tool_calls = vec![ToolCall {
        tool_id: "tu-752".into(),
        name: "Agent".into(),
        input_json: serde_json::json!({"subagent_type": "general-purpose"}).to_string(),
        complete: true,
    }];
    let dispatching = capture(&fx, dispatching).await;
    let Some(dispatching_turn) = columns(&fx.handle, dispatching).await?.operator_turn_id else {
        anyhow::bail!("the dispatching request opened no turn");
    };
    let mut launch = primary(&session, "");
    launch.is_tool_loop = true;
    launch.turn_type = "tool_loop".into();
    launch.tool_results_in_body = vec![launched("tu-752", AGENT)];
    capture(&fx, launch).await;

    let first = capture(&fx, worker(&session, 1)).await;
    let second = capture(&fx, worker(&session, 3)).await;

    assert_written_once(&fx.handle, first).await?;
    assert_written_once(&fx.handle, second).await?;
    let first_cols = columns(&fx.handle, first).await?;
    let second_cols = columns(&fx.handle, second).await?;
    assert!(first_cols.agent_instance_id.is_some());
    assert_eq!(second_cols.agent_instance_id, first_cols.agent_instance_id);
    assert_eq!(second_cols.operator_turn_id, Some(dispatching_turn));
    assert_eq!(second_cols.predecessor_request_id, Some(row(first)));
    assert!(second_cols.request_number > first_cols.request_number);
    assert!(first_cols.request_number.is_some());
    fx.db.cleanup().await
}

#[tokio::test]
async fn aborted_request_is_inserted_once_with_its_error_and_never_pending() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let session = uuid::Uuid::new_v4().to_string();
    let id = open(&fx, primary(&session, "Implement the requested change")).await;
    stream_text(&fx, id, &["half an answer"]).await;

    RequestStore::close_aborted_request_in_db(&fx.store, id, AbortCause::StreamCutShort).await;
    RequestStore::close_aborted_request_in_db(&fx.store, id, AbortCause::ClientCancelled).await;

    assert_written_once(&fx.handle, id).await?;
    assert_eq!(inserted_statuses(&fx.handle, id).await?, vec!["error"]);
    let messages: Vec<String> =
        sqlx::query_scalar("SELECT message FROM requests.errors WHERE request_id = $1")
            .bind(row(id))
            .fetch_all(&fx.handle.pool)
            .await?;
    assert_eq!(messages, vec!["stream aborted"]);
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM public.row_writes WHERE status IN ('pending', 'streaming')",
    )
    .fetch_one(&fx.handle.pool)
    .await?;
    assert_eq!(pending, 0);
    fx.db.cleanup().await
}

#[tokio::test]
async fn open_turn_with_slash_prompt_sets_subject_without_update() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let session = uuid::Uuid::new_v4().to_string();
    let id = capture(&fx, primary(&session, "/review the open pull request")).await;

    let Some(turn_id) = columns(&fx.handle, id).await?.operator_turn_id else {
        anyhow::bail!("the operator request opened no turn");
    };
    let (command, agent): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT subject_command, subject_agent FROM memory.operator_turns WHERE id = $1",
    )
    .bind(turn_id)
    .fetch_one(&fx.handle.pool)
    .await?;
    assert_eq!(command.as_deref(), Some("/review"));
    assert_eq!(agent.as_deref(), Some("main"));
    assert_eq!(
        writes(&fx.handle, "memory.operator_turns", "UPDATE", turn_id).await?,
        0
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn materialize_unchanged_closed_turn_writes_no_row() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let session = uuid::Uuid::new_v4().to_string();
    let first = capture(&fx, primary(&session, "Implement the requested change")).await;
    let Some(turn_id) = columns(&fx.handle, first).await?.operator_turn_id else {
        anyhow::bail!("the operator request opened no turn");
    };
    capture(&fx, primary(&session, "Now write the tests")).await;
    let closed: bool =
        sqlx::query_scalar("SELECT closed_at IS NOT NULL FROM memory.operator_turns WHERE id = $1")
            .bind(turn_id)
            .fetch_one(&fx.handle.pool)
            .await?;
    assert!(closed);
    sqlx::query("DELETE FROM public.row_writes")
        .execute(&fx.handle.pool)
        .await?;

    let mut tx = fx.handle.pool.begin().await?;
    materialize_turn_aggregates(&mut tx, turn_id).await?;
    tx.commit().await?;

    assert_eq!(
        writes(&fx.handle, "memory.operator_turns", "UPDATE", turn_id).await?,
        0
    );
    fx.db.cleanup().await
}
