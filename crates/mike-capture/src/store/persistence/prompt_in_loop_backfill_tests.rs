use super::request_lifecycle_close::AbortCause;
use super::request_write::IdMode;
use super::test_support;
use super::{HeldPolicy, PersistHandle};
use crate::store::models::{InterceptedRequest, RequestId, RequestStatus};
use crate::store::persistence::capture_repo::CapturePersist as _;
use crate::types::ToolCall;

const BACKFILL: [&str; 3] = [
    include_str!(
        "../../../../mike-base/src/store/persistence/migrations/20261228100000_open_turns_for_prompts_in_tool_loops.sql"
    ),
    include_str!(
        "../../../../mike-base/src/store/persistence/migrations/20261228100001_stamp_prompt_in_loop_turn_members.sql"
    ),
    include_str!(
        "../../../../mike-base/src/store/persistence/migrations/20261228100002_refresh_prompt_in_loop_turns.sql"
    ),
];

const SKILL_TEXT: &str = "Base directory for this skill: /home/u/.claude/skills/deploy\n\n# Deploy";
const MID_TURN: &str = "The user sent a new message while you were working:\nuse the other branch";
const INTERRUPT: &str = "[Request interrupted by user for tool use]merge them instead";
const NEW_PROMPT: &str = "no, take the other approach";

fn request(
    session: &str,
    id: u64,
    prompt_id: &str,
    tool_loop: bool,
    text: &str,
) -> InterceptedRequest {
    let mut req = crate::store::tests::make_test_request(Some(RequestId::from_raw(id)), session);
    req.turn_origin = "primary".into();
    req.turn_type = if tool_loop {
        "tool_loop"
    } else {
        "user_prompt"
    }
    .into();
    req.is_tool_loop = tool_loop;
    req.human_prompt = text.into();
    req.last_user_message = text.into();
    req.request_headers = vec![("x-claude-code-prompt-id".into(), prompt_id.into())];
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

async fn abort(handle: &PersistHandle, mut req: InterceptedRequest) -> anyhow::Result<()> {
    req.status = RequestStatus::Error(AbortCause::ClientCancelled.error_message().into());
    req.response_status = None;
    req.completed_at = Some(chrono::Utc::now());
    handle
        .capture_rows()
        .record_request(&req, HeldPolicy::WriteNow)
        .await?;
    Ok(())
}

async fn seed_capture(handle: &PersistHandle, s: &str) -> anyhow::Result<()> {
    capture(handle, request(s, 574_801, "p-a", false, "fix the parser")).await?;
    capture(handle, request(s, 574_802, "p-a", true, MID_TURN)).await?;
    abort(handle, request(s, 574_803, "p-a", true, "")).await?;
    capture(handle, request(s, 574_804, "p-a", true, SKILL_TEXT)).await?;
    capture(handle, request(s, 574_805, "p-b", true, NEW_PROMPT)).await?;
    let mut with_call = request(s, 574_806, "p-b", true, "");
    with_call.tool_calls = vec![ToolCall {
        tool_id: "tu-574-806".into(),
        name: "Read".into(),
        input_json: serde_json::json!({"file_path": "/tmp/x.rs"}).to_string(),
        complete: true,
    }];
    capture(handle, with_call).await?;
    capture(handle, request(s, 574_807, "p-c", true, INTERRUPT)).await?;
    capture(handle, request(s, 574_808, "p-c", true, "")).await?;
    capture(handle, request(s, 574_809, "p-d", false, "now deploy")).await?;
    Ok(())
}

async fn forget_turns_started_at(handle: &PersistHandle, starts: &[i64]) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE requests.requests r SET operator_turn_id = NULL
           FROM memory.operator_turns t
          WHERE t.id = r.operator_turn_id AND t.start_request_id = ANY($1)",
    )
    .bind(starts)
    .execute(&handle.pool)
    .await?;
    sqlx::query("DELETE FROM memory.operator_turns WHERE start_request_id = ANY($1)")
        .bind(starts)
        .execute(&handle.pool)
        .await?;
    Ok(())
}

async fn run_backfill(handle: &PersistHandle) -> anyhow::Result<()> {
    let mut conn = handle.pool.acquire().await?;
    for sql in BACKFILL {
        let mut tx = sqlx::Acquire::begin(&mut *conn).await?;
        sqlx::raw_sql(sql).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct TurnRow {
    start_request_id: i64,
    end_request_id: Option<i64>,
    closed: bool,
    outcome_evidence_request_id: Option<i64>,
    opened_by: Option<String>,
    user_prompt: Option<String>,
    tool_call_count: Option<i64>,
}

async fn turns(handle: &PersistHandle, s: &str) -> anyhow::Result<Vec<TurnRow>> {
    Ok(sqlx::query_as(
        "SELECT t.start_request_id, t.end_request_id, t.closed_at IS NOT NULL AS closed,
                t.outcome_evidence_request_id, t.opened_by, t.user_prompt,
                t.tool_call_count::bigint AS tool_call_count
           FROM memory.operator_turns t
           JOIN sessions.sessions s ON s.id = t.session_id
          WHERE s.session_uuid = $1::text::uuid
          ORDER BY t.start_request_id",
    )
    .bind(s)
    .fetch_all(&handle.pool)
    .await?)
}

async fn membership(handle: &PersistHandle) -> anyhow::Result<Vec<(i64, Option<i64>)>> {
    Ok(sqlx::query_as(
        "SELECT r.id, t.start_request_id
           FROM requests.requests r
           LEFT JOIN memory.operator_turns t ON t.id = r.operator_turn_id
          WHERE r.id BETWEEN 574801 AND 574809
          ORDER BY r.id",
    )
    .fetch_all(&handle.pool)
    .await?)
}

fn backfilled(start: i64, end: i64, evidence: i64, prompt: &str, calls: i64) -> TurnRow {
    TurnRow {
        start_request_id: start,
        end_request_id: Some(end),
        closed: true,
        outcome_evidence_request_id: Some(evidence),
        opened_by: Some("operator".into()),
        user_prompt: Some(prompt.into()),
        tool_call_count: Some(calls),
    }
}

#[tokio::test]
async fn prompt_in_loop_backfill_turnless_candidates_get_closed_turns_and_others_stay()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let s = uuid::Uuid::new_v4().to_string();
    seed_capture(&handle, &s).await?;
    forget_turns_started_at(&handle, &[574_805, 574_807]).await?;

    let before = membership(&handle).await?;
    run_backfill(&handle).await?;
    let rows = turns(&handle, &s).await?;

    let starts: Vec<i64> = rows.iter().map(|t| t.start_request_id).collect();
    assert_eq!(starts, vec![574_801, 574_802, 574_805, 574_807, 574_809]);
    assert_eq!(
        rows[2],
        backfilled(574_805, 574_806, 574_807, NEW_PROMPT, 1)
    );
    assert_eq!(rows[3], backfilled(574_807, 574_808, 574_809, INTERRUPT, 0));
    assert_eq!(
        membership(&handle).await?,
        vec![
            (574_801, Some(574_801)),
            (574_802, Some(574_802)),
            (574_803, Some(574_802)),
            (574_804, None),
            (574_805, Some(574_805)),
            (574_806, Some(574_805)),
            (574_807, Some(574_807)),
            (574_808, Some(574_807)),
            (574_809, Some(574_809)),
        ]
    );
    assert_eq!(before[3], (574_804, None));

    run_backfill(&handle).await?;
    assert_eq!(
        turns(&handle, &s).await?.len(),
        5,
        "a second run opens nothing"
    );
    db.cleanup().await?;
    Ok(())
}
