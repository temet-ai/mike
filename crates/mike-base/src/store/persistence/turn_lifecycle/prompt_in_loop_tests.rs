use super::disposition_for_request;
use crate::store::models::{InterceptedRequest, RequestId, RequestStatus};
use crate::store::persistence::request_lifecycle_close::AbortCause;
use crate::store::persistence::{HeldPolicy, PersistHandle, test_support};
use crate::wire::genuine::SessionPromptFacts;
use crate::wire::genuine::disposition::TurnDisposition;

const SKILL_TEXT: &str = "Base directory for this skill: /home/u/.claude/skills/deploy\n\n# Deploy";
const MID_TURN: &str = "The user sent a new message while you were working:\nstop, use the other branch\n\nThis is how Claude Code surfaces messages the user sends mid-turn. Address the message above as you continue this turn.";
const INTERRUPT: &str = "[Request interrupted by user for tool use]merge them instead";

struct Step<'a> {
    id: u64,
    prompt_id: Option<&'a str>,
    tool_loop: bool,
    text: &'a str,
}

fn request(session: &str, step: &Step<'_>) -> InterceptedRequest {
    let mut req =
        crate::store::tests::make_test_request(Some(RequestId::from_raw(step.id)), session);
    req.turn_origin = "primary".into();
    req.turn_type = if step.tool_loop {
        "tool_loop"
    } else {
        "user_prompt"
    }
    .into();
    req.is_tool_loop = step.tool_loop;
    req.human_prompt = step.text.into();
    req.last_user_message = step.text.into();
    req.request_headers = step
        .prompt_id
        .map(|id| vec![("x-claude-code-prompt-id".to_string(), id.to_string())])
        .unwrap_or_default();
    req.completed_at = Some(req.created_at);
    req
}

async fn capture(handle: &PersistHandle, session: &str, step: Step<'_>) -> anyhow::Result<()> {
    let req = request(session, &step);
    handle.record_request(&req, HeldPolicy::WriteNow).await?;
    Ok(())
}

async fn abort(handle: &PersistHandle, session: &str, step: Step<'_>) -> anyhow::Result<()> {
    let mut req = request(session, &step);
    req.status = RequestStatus::Error(AbortCause::ClientCancelled.error_message().into());
    req.response_status = None;
    handle.record_request(&req, HeldPolicy::WriteNow).await?;
    Ok(())
}

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct TurnRow {
    start_request_id: i64,
    closed: bool,
    outcome_evidence_request_id: Option<i64>,
    opened_by: Option<String>,
}

async fn turns(handle: &PersistHandle, session: &str) -> anyhow::Result<Vec<TurnRow>> {
    Ok(sqlx::query_as(
        "SELECT t.start_request_id, t.closed_at IS NOT NULL AS closed,
                t.outcome_evidence_request_id, t.opened_by
           FROM memory.operator_turns t
           JOIN sessions.sessions s ON s.id = t.session_id
          WHERE s.session_uuid = $1::text::uuid
          ORDER BY t.start_request_id",
    )
    .bind(session)
    .fetch_all(&handle.pool)
    .await?)
}

async fn turn_start_of(handle: &PersistHandle, request_id: i64) -> anyhow::Result<Option<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT t.start_request_id
           FROM requests.requests r
           JOIN memory.operator_turns t ON t.id = r.operator_turn_id
          WHERE r.id = $1",
    )
    .bind(request_id)
    .fetch_optional(&handle.pool)
    .await?)
}

fn open_turn(start: i64) -> TurnRow {
    TurnRow {
        start_request_id: start,
        closed: false,
        outcome_evidence_request_id: None,
        opened_by: Some("operator".into()),
    }
}

fn closed_turn(start: i64, evidence: Option<i64>) -> TurnRow {
    TurnRow {
        start_request_id: start,
        closed: true,
        outcome_evidence_request_id: evidence,
        opened_by: Some("operator".into()),
    }
}

fn step<'a>(id: u64, prompt_id: Option<&'a str>, tool_loop: bool, text: &'a str) -> Step<'a> {
    Step {
        id,
        prompt_id,
        tool_loop,
        text,
    }
}

#[test]
fn prompt_in_loop_skill_text_and_markers_are_operator_class() {
    let session = uuid::Uuid::new_v4().to_string();
    for text in [SKILL_TEXT, MID_TURN, INTERRUPT, "no, the other one"] {
        let req = request(&session, &step(1, Some("a"), true, text));
        assert_eq!(
            disposition_for_request(&req, SessionPromptFacts::default()),
            TurnDisposition::PromptInLoop
        );
    }
}

#[tokio::test]
async fn prompt_in_loop_new_prompt_id_opens_turn_and_closes_running() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let s = uuid::Uuid::new_v4().to_string();
    capture(
        &handle,
        &s,
        step(574_101, Some("p-a"), false, "fix the bug"),
    )
    .await?;
    capture(&handle, &s, step(574_102, Some("p-a"), true, "")).await?;
    capture(
        &handle,
        &s,
        step(574_103, Some("p-b"), true, "no, do it the other way"),
    )
    .await?;
    capture(&handle, &s, step(574_104, Some("p-b"), true, "")).await?;

    assert_eq!(
        turns(&handle, &s).await?,
        vec![closed_turn(574_101, Some(574_103)), open_turn(574_103)]
    );
    assert_eq!(turn_start_of(&handle, 574_102).await?, Some(574_101));
    assert_eq!(turn_start_of(&handle, 574_104).await?, Some(574_103));
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn prompt_in_loop_same_prompt_id_skill_text_extends_running_turn() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let s = uuid::Uuid::new_v4().to_string();
    capture(&handle, &s, step(574_201, Some("p-a"), false, "/deploy")).await?;
    capture(&handle, &s, step(574_202, Some("p-a"), true, SKILL_TEXT)).await?;

    assert_eq!(turns(&handle, &s).await?, vec![open_turn(574_201)]);
    assert_eq!(turn_start_of(&handle, 574_202).await?, Some(574_201));
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn prompt_in_loop_mid_turn_message_same_id_opens_turn() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let s = uuid::Uuid::new_v4().to_string();
    capture(&handle, &s, step(574_301, Some("p-a"), false, "ship it")).await?;
    capture(&handle, &s, step(574_302, Some("p-a"), true, MID_TURN)).await?;
    capture(&handle, &s, step(574_303, Some("p-a"), true, SKILL_TEXT)).await?;

    assert_eq!(
        turns(&handle, &s).await?,
        vec![closed_turn(574_301, Some(574_302)), open_turn(574_302)]
    );
    assert_eq!(turn_start_of(&handle, 574_303).await?, Some(574_302));
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn prompt_in_loop_interrupt_after_abort_opens_turn() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let s = uuid::Uuid::new_v4().to_string();
    capture(
        &handle,
        &s,
        step(574_401, Some("p-a"), false, "run the tests"),
    )
    .await?;
    abort(&handle, &s, step(574_402, Some("p-a"), true, "")).await?;
    capture(&handle, &s, step(574_403, Some("p-b"), true, INTERRUPT)).await?;

    assert_eq!(
        turns(&handle, &s).await?,
        vec![closed_turn(574_401, None), open_turn(574_403)]
    );
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn prompt_in_loop_without_header_only_markers_open_turns() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let s = uuid::Uuid::new_v4().to_string();
    capture(&handle, &s, step(574_501, None, false, "look at the logs")).await?;
    capture(&handle, &s, step(574_502, None, true, "and the other file")).await?;
    capture(&handle, &s, step(574_503, None, true, INTERRUPT)).await?;
    capture(&handle, &s, step(574_504, None, true, MID_TURN)).await?;

    assert_eq!(
        turns(&handle, &s).await?,
        vec![
            closed_turn(574_501, Some(574_503)),
            closed_turn(574_503, Some(574_504)),
            open_turn(574_504),
        ]
    );
    assert_eq!(turn_start_of(&handle, 574_502).await?, Some(574_501));
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn prompt_in_loop_aborted_interrupt_request_gets_its_own_turn() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let s = uuid::Uuid::new_v4().to_string();
    capture(
        &handle,
        &s,
        step(574_601, Some("p-a"), false, "refactor it"),
    )
    .await?;
    abort(&handle, &s, step(574_602, Some("p-b"), true, INTERRUPT)).await?;

    let rows = turns(&handle, &s).await?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].start_request_id, 574_601);
    assert!(rows[0].closed);
    assert_eq!(rows[1].start_request_id, 574_602);
    assert_eq!(rows[1].opened_by.as_deref(), Some("operator"));
    assert_eq!(turn_start_of(&handle, 574_602).await?, Some(574_602));
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn prompt_in_loop_aborted_same_prompt_tool_loop_opens_nothing() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let s = uuid::Uuid::new_v4().to_string();
    capture(
        &handle,
        &s,
        step(574_701, Some("p-a"), false, "refactor it"),
    )
    .await?;
    abort(&handle, &s, step(574_702, Some("p-a"), true, SKILL_TEXT)).await?;

    assert_eq!(turns(&handle, &s).await?, vec![closed_turn(574_701, None)]);
    assert_eq!(turn_start_of(&handle, 574_702).await?, Some(574_701));
    db.cleanup().await?;
    Ok(())
}

async fn cut(handle: &PersistHandle, session: &str, id: u64) -> anyhow::Result<()> {
    let mut req = request(session, &step(id, Some("p-a"), true, SKILL_TEXT));
    req.status = RequestStatus::Error(AbortCause::StreamCutShort.error_message().into());
    req.intercepted = true;
    handle.record_request(&req, HeldPolicy::WriteNow).await?;
    Ok(())
}

async fn turn_end(handle: &PersistHandle, session: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT t.end_request_id
           FROM memory.operator_turns t
           JOIN sessions.sessions s ON s.id = t.session_id
          WHERE s.session_uuid = $1::text::uuid",
    )
    .bind(session)
    .fetch_one(&handle.pool)
    .await?)
}

#[tokio::test]
async fn cut_reply_recorded_as_an_error_leaves_the_turn_open_for_its_correction()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let s = uuid::Uuid::new_v4().to_string();
    capture(
        &handle,
        &s,
        step(574_801, Some("p-a"), false, "refactor it"),
    )
    .await?;
    cut(&handle, &s, 574_802).await?;
    capture(&handle, &s, step(574_803, Some("p-a"), true, SKILL_TEXT)).await?;

    capture(&handle, &s, step(574_805, Some("p-a"), true, SKILL_TEXT)).await?;
    cut(&handle, &s, 574_804).await?;

    assert_eq!(turns(&handle, &s).await?, vec![open_turn(574_801)]);
    assert_eq!(turn_end(&handle, &s).await?, 574_805);
    for request in [574_802, 574_803, 574_804] {
        assert_eq!(turn_start_of(&handle, request).await?, Some(574_801));
    }
    db.cleanup().await?;
    Ok(())
}
