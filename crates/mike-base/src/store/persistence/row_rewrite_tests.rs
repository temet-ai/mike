use crate::store::models::{InterceptedRequest, RequestId, RequestStatus};
use crate::store::persistence::request_write::IdMode;
use crate::store::persistence::{PersistHandle, test_support, turn_lifecycle};

async fn count_rewrites(handle: &PersistHandle) -> anyhow::Result<()> {
    sqlx::raw_sql(
        "CREATE TABLE public.row_rewrites (tbl text NOT NULL, row_id bigint NOT NULL);
         CREATE FUNCTION public.count_row_rewrite() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             INSERT INTO public.row_rewrites VALUES (TG_TABLE_SCHEMA || '.' || TG_TABLE_NAME, NEW.id);
             RETURN NULL;
         END $$;
         CREATE TRIGGER count_request_rewrites AFTER UPDATE ON requests.requests
         FOR EACH ROW EXECUTE FUNCTION public.count_row_rewrite();
         CREATE TRIGGER count_turn_rewrites AFTER UPDATE ON memory.operator_turns
         FOR EACH ROW EXECUTE FUNCTION public.count_row_rewrite();",
    )
    .execute(&handle.pool)
    .await?;
    Ok(())
}

async fn forget_rewrites(handle: &PersistHandle) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM public.row_rewrites")
        .execute(&handle.pool)
        .await?;
    Ok(())
}

async fn rewrites(handle: &PersistHandle, table: &str, row_id: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM public.row_rewrites WHERE tbl = $1 AND row_id = $2",
    )
    .bind(table)
    .bind(row_id)
    .fetch_one(&handle.pool)
    .await?)
}

async fn table_rewrites(handle: &PersistHandle, table: &str) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM public.row_rewrites WHERE tbl = $1")
            .bind(table)
            .fetch_one(&handle.pool)
            .await?,
    )
}

fn operator_request(session: &str, id: u64, prompt: &str) -> InterceptedRequest {
    let mut req = crate::store::tests::make_test_request(Some(RequestId::from_raw(id)), session);
    req.human_prompt = prompt.into();
    req.last_user_message = prompt.into();
    req.status = RequestStatus::Pending;
    req
}

fn subagent_request(session: &str, id: u64, with_body: bool) -> InterceptedRequest {
    let mut req = crate::store::tests::make_test_request(Some(RequestId::from_raw(id)), session);
    req.turn_origin = "subagent".into();
    req.claude_code_agent_id = Some(format!("agent-{id}"));
    req.human_prompt = "Look up the callers".into();
    req.last_user_message = "Look up the callers".into();
    if with_body {
        req.request_body = Some(bytes::Bytes::from_static(
            br#"{"model":"claude-sonnet-4-20250514","max_tokens":1024,"messages":[{"role":"user","content":"Look up the callers"}]}"#,
        ));
    }
    req
}

async fn complete(handle: &PersistHandle, req: &mut InterceptedRequest) -> anyhow::Result<()> {
    req.status = RequestStatus::Complete;
    req.completed_at = Some(chrono::Utc::now());
    handle.snapshot_request(req).await?;
    Ok(())
}

async fn request_turn(handle: &PersistHandle, id: u64) -> anyhow::Result<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT operator_turn_id FROM requests.requests WHERE id = $1")
            .bind(id as i64)
            .fetch_one(&handle.pool)
            .await?,
    )
}

#[tokio::test]
async fn snapshot_operator_request_joining_turn_writes_request_row_once() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    count_rewrites(&handle).await?;
    let session = uuid::Uuid::new_v4().to_string();
    let mut req = operator_request(&session, 947001, "Implement the requested change");
    handle
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await?;
    forget_rewrites(&handle).await?;

    complete(&handle, &mut req).await?;

    assert_eq!(rewrites(&handle, "requests.requests", 947001).await?, 1);
    assert!(request_turn(&handle, 947001).await?.is_some());
    let status: String = sqlx::query_scalar(
        "SELECT st.code FROM requests.requests r
           JOIN requests.statuses st ON st.id = r.status_id
          WHERE r.id = $1",
    )
    .bind(947001_i64)
    .fetch_one(&handle.pool)
    .await?;
    assert_eq!(status, "complete");
    db.cleanup().await
}

#[tokio::test]
async fn insert_subagent_request_with_instance_writes_request_row_once() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    count_rewrites(&handle).await?;
    let session = uuid::Uuid::new_v4().to_string();
    let req = subagent_request(&session, 947101, true);

    let outcome = handle
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await?;

    let bound: Option<i64> =
        sqlx::query_scalar("SELECT agent_instance_id FROM requests.requests WHERE id = $1")
            .bind(947101_i64)
            .fetch_one(&handle.pool)
            .await?;
    assert!(outcome.agent_instance_id.is_some());
    assert_eq!(bound, outcome.agent_instance_id);
    assert_eq!(rewrites(&handle, "requests.requests", 947101).await?, 1);
    db.cleanup().await
}

#[tokio::test]
async fn insert_subagent_request_without_body_still_binds_instance() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    count_rewrites(&handle).await?;
    let session = uuid::Uuid::new_v4().to_string();
    let req = subagent_request(&session, 947201, false);

    let outcome = handle
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await?;

    let bound: Option<i64> =
        sqlx::query_scalar("SELECT agent_instance_id FROM requests.requests WHERE id = $1")
            .bind(947201_i64)
            .fetch_one(&handle.pool)
            .await?;
    assert!(outcome.agent_instance_id.is_some());
    assert_eq!(bound, outcome.agent_instance_id);
    assert_eq!(rewrites(&handle, "requests.requests", 947201).await?, 1);
    db.cleanup().await
}

#[tokio::test]
async fn open_turn_with_slash_prompt_sets_subject_without_update() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    count_rewrites(&handle).await?;
    let session = uuid::Uuid::new_v4().to_string();
    let mut req = operator_request(&session, 947301, "/review the open pull request");
    handle
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await?;
    forget_rewrites(&handle).await?;

    complete(&handle, &mut req).await?;

    let Some(turn_id) = request_turn(&handle, 947301).await? else {
        anyhow::bail!("the operator request opened no turn");
    };
    let (command, agent): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT subject_command, subject_agent FROM memory.operator_turns WHERE id = $1",
    )
    .bind(turn_id)
    .fetch_one(&handle.pool)
    .await?;
    assert_eq!(command.as_deref(), Some("/review"));
    assert_eq!(agent.as_deref(), Some("main"));
    assert_eq!(
        rewrites(&handle, "memory.operator_turns", turn_id).await?,
        0
    );
    db.cleanup().await
}

#[tokio::test]
async fn materialize_unchanged_closed_turn_writes_no_row() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    count_rewrites(&handle).await?;
    let session = uuid::Uuid::new_v4().to_string();
    let mut first = operator_request(&session, 947401, "Implement the requested change");
    handle
        .insert_request_initial(&first, true, IdMode::Ensure)
        .await?;
    complete(&handle, &mut first).await?;
    let Some(turn_id) = request_turn(&handle, 947401).await? else {
        anyhow::bail!("the operator request opened no turn");
    };
    let mut second = operator_request(&session, 947402, "Now write the tests");
    handle
        .insert_request_initial(&second, false, IdMode::Ensure)
        .await?;
    complete(&handle, &mut second).await?;
    let closed: bool =
        sqlx::query_scalar("SELECT closed_at IS NOT NULL FROM memory.operator_turns WHERE id = $1")
            .bind(turn_id)
            .fetch_one(&handle.pool)
            .await?;
    assert!(closed);
    forget_rewrites(&handle).await?;

    let mut tx = handle.pool.begin().await?;
    turn_lifecycle::materialize_turn_aggregates(&mut tx, turn_id).await?;
    tx.commit().await?;

    assert_eq!(table_rewrites(&handle, "memory.operator_turns").await?, 0);
    db.cleanup().await
}
