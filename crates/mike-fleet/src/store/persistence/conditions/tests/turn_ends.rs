use chrono::{DateTime, Duration, SubsecRound, Utc};
use serde_json::json;
use sqlx::PgPool;

use super::{SeededSession, fixture, new_condition, seeded_session};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::conditions::ConditionRow;
use crate::store::persistence::conditions::words::WordsGate;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::session_state::turn_ends::TurnEnd;

const TURN_MS: i64 = 60_000;

fn seconds_ago(seconds: i64) -> DateTime<Utc> {
    (Utc::now() - Duration::seconds(seconds)).trunc_subsecs(3)
}

async fn answer_stored(
    pool: &PgPool,
    session_id: i64,
    completed: DateTime<Utc>,
    stop_reason: &str,
) -> anyhow::Result<i64> {
    request_stored(pool, session_id, completed, stop_reason, "primary").await
}

async fn request_stored(
    pool: &PgPool,
    session_id: i64,
    completed: DateTime<Utc>,
    stop_reason: &str,
    origin: &str,
) -> anyhow::Result<i64> {
    let request: i64 = sqlx::query_scalar(
        "INSERT INTO requests.requests (
             session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
             status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id,
             created_at, completed_at)
         SELECT s.id, s.project_id, rm.id, '/v1/messages', false, 1, false, rs.id, '{}'::jsonb,
                '', '', rtt.id, rto.id, $2 - interval '1 second', $2
           FROM sessions.sessions s, requests.methods rm, requests.statuses rs,
                requests.turn_types rtt, requests.turn_origins rto
          WHERE s.id = $1 AND rm.code = 'POST' AND rs.code = 'complete'
            AND rtt.code = 'user_prompt' AND rto.code = $3
         RETURNING id",
    )
    .bind(session_id)
    .bind(completed)
    .bind(origin)
    .fetch_one(pool)
    .await?;
    sqlx::query(
        "INSERT INTO responses.responses (request_id, response_status, stop_reason_id, completed_at)
         SELECT $1, 200, sr.id, $2 FROM responses.stop_reasons sr WHERE sr.code = $3",
    )
    .bind(request)
    .bind(completed)
    .bind(stop_reason)
    .execute(pool)
    .await?;
    Ok(request)
}

async fn turn(
    pool: &PgPool,
    session: &SeededSession,
    requests: &[i64],
    closed_at: Option<DateTime<Utc>>,
) -> anyhow::Result<()> {
    let turn: i64 = sqlx::query_scalar(
        "INSERT INTO memory.operator_turns
             (session_id, project_id, start_request_id, end_request_id, closed_at)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(session.row_id)
    .bind(session.project_id)
    .bind(requests.first())
    .bind(requests.last())
    .bind(closed_at)
    .fetch_one(pool)
    .await?;
    sqlx::query("UPDATE requests.requests SET operator_turn_id = $1 WHERE id = ANY($2)")
        .bind(turn)
        .bind(requests)
        .execute(pool)
        .await?;
    Ok(())
}

async fn end_reported(
    handle: &PersistHandle,
    session: &SeededSession,
    at: DateTime<Utc>,
    outcome: &str,
) -> anyhow::Result<()> {
    let end = TurnEnd {
        at,
        outcome: Some(outcome.to_owned()),
        duration_ms: Some(TURN_MS),
    };
    Ok(handle.record_turn_end(session.uuid, end).await?)
}

async fn reported_long_ago(
    pool: &PgPool,
    session: &SeededSession,
    seconds: i64,
) -> anyhow::Result<()> {
    sqlx::query("UPDATE state.session_turn_ends SET reported_at = $2 WHERE session_id = $1")
        .bind(session.row_id)
        .bind(seconds_ago(seconds))
        .execute(pool)
        .await?;
    Ok(())
}

async fn turn_ended_since(
    handle: &PersistHandle,
    session: &SeededSession,
    since: DateTime<Utc>,
) -> anyhow::Result<bool> {
    let mut new = new_condition("session_turn_ended", json!({"session_uuid": session.uuid}));
    new.not_before = since;
    let row = handle.fleet().insert_condition(&new).await?;
    Ok(handle.fleet().condition_holds(&row, Utc::now()).await?)
}

async fn words_condition(
    handle: &PersistHandle,
    session: &SeededSession,
) -> anyhow::Result<ConditionRow> {
    let new = new_condition(
        "words",
        json!({"text": "the build is green", "session_uuid": session.uuid}),
    );
    Ok(handle.fleet().insert_condition(&new).await?)
}

async fn gate(
    handle: &PersistHandle,
    session: &SeededSession,
    row: &ConditionRow,
) -> anyhow::Result<WordsGate> {
    handle
        .fleet()
        .words_gate(row.id, session.uuid, row.not_before)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the watched session has no gate"))
}

#[tokio::test]
async fn session_turn_ended_reported_end_of_an_open_turn_holds() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let session = seeded_session(&f.handle).await?;
    let since = seconds_ago(30);
    let request =
        answer_stored(f.handle.pool(), session.row_id, seconds_ago(2), "end_turn").await?;
    turn(f.handle.pool(), &session, &[request], None).await?;
    assert!(!turn_ended_since(&f.handle, &session, since).await?);

    end_reported(&f.handle, &session, seconds_ago(1), "answer").await?;

    assert!(turn_ended_since(&f.handle, &session, since).await?);
    f.db.cleanup().await
}

#[tokio::test]
async fn session_turn_ended_reported_turn_closed_later_does_not_end_twice() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let session = seeded_session(&f.handle).await?;
    let pool = f.handle.pool();
    let answer = answer_stored(pool, session.row_id, seconds_ago(301), "end_turn").await?;
    let monitor = request_stored(
        pool,
        session.row_id,
        seconds_ago(290),
        "end_turn",
        "monitor_sidecar",
    )
    .await?;
    end_reported(&f.handle, &session, seconds_ago(300), "answer").await?;
    reported_long_ago(pool, &session, 300).await?;
    turn(pool, &session, &[answer, monitor], Some(seconds_ago(5))).await?;
    let between = seconds_ago(100);
    assert!(!turn_ended_since(&f.handle, &session, between).await?);

    let unreported = answer_stored(pool, session.row_id, seconds_ago(50), "end_turn").await?;
    turn(pool, &session, &[unreported], Some(seconds_ago(4))).await?;
    assert!(turn_ended_since(&f.handle, &session, between).await?);
    f.db.cleanup().await
}

#[tokio::test]
async fn turn_ends_slow_client_clock_counts_from_the_report() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let session = seeded_session(&f.handle).await?;
    let registered = seconds_ago(5);
    answer_stored(f.handle.pool(), session.row_id, seconds_ago(31), "end_turn").await?;
    end_reported(&f.handle, &session, seconds_ago(30), "answer").await?;
    assert!(turn_ended_since(&f.handle, &session, registered).await?);
    f.db.cleanup().await
}

#[tokio::test]
async fn words_gate_reported_end_waits_for_the_stored_answer() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let session = seeded_session(&f.handle).await?;
    let pool = f.handle.pool();
    let row = words_condition(&f.handle, &session).await?;
    answer_stored(pool, session.row_id, seconds_ago(3), "tool_use").await?;
    end_reported(&f.handle, &session, seconds_ago(1), "answer").await?;
    let waiting = gate(&f.handle, &session, &row).await?;
    assert!(waiting.answer_due && !waiting.turn_landed);

    answer_stored(pool, session.row_id, seconds_ago(1), "end_turn").await?;
    let stored = gate(&f.handle, &session, &row).await?;
    assert!(stored.turn_landed && !stored.answer_due);
    f.db.cleanup().await
}

#[tokio::test]
async fn words_gate_answer_of_the_turn_before_is_not_this_turns_answer() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let session = seeded_session(&f.handle).await?;
    let row = words_condition(&f.handle, &session).await?;
    let before = seconds_ago(1 + TURN_MS / 1000 + 5);
    answer_stored(f.handle.pool(), session.row_id, before, "end_turn").await?;
    end_reported(&f.handle, &session, seconds_ago(1), "answer").await?;
    assert!(gate(&f.handle, &session, &row).await?.answer_due);
    f.db.cleanup().await
}

#[tokio::test]
async fn words_gate_answer_never_stored_is_let_through_after_ten_seconds() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let session = seeded_session(&f.handle).await?;
    let row = words_condition(&f.handle, &session).await?;
    end_reported(&f.handle, &session, seconds_ago(11), "answer").await?;
    assert!(gate(&f.handle, &session, &row).await?.answer_due);
    reported_long_ago(f.handle.pool(), &session, 11).await?;
    let gate = gate(&f.handle, &session, &row).await?;
    assert!(gate.turn_landed && !gate.answer_due);
    f.db.cleanup().await
}

#[tokio::test]
async fn words_gate_aborted_turn_waits_for_no_answer() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let session = seeded_session(&f.handle).await?;
    let row = words_condition(&f.handle, &session).await?;
    answer_stored(f.handle.pool(), session.row_id, seconds_ago(3), "tool_use").await?;
    end_reported(&f.handle, &session, seconds_ago(1), "aborted").await?;
    let gate = gate(&f.handle, &session, &row).await?;
    assert!(gate.turn_landed && !gate.answer_due);
    f.db.cleanup().await
}

#[tokio::test]
async fn words_gate_turn_judged_once_until_another_ends() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let session = seeded_session(&f.handle).await?;
    let row = words_condition(&f.handle, &session).await?;
    let fleet = f.handle.fleet();
    end_reported(&f.handle, &session, seconds_ago(20), "aborted").await?;
    let first = gate(&f.handle, &session, &row).await?;
    assert!(first.turn_landed && first.ended_since_check);
    let through = first
        .through
        .ok_or_else(|| anyhow::anyhow!("a landed turn has no time"))?;

    fleet.stamp_condition_checked(row.id).await?;
    assert!(!gate(&f.handle, &session, &row).await?.ended_since_check);
    fleet
        .mark_condition_judged(row.id, through, ("not_yet", "nothing yet"))
        .await?;
    assert!(!gate(&f.handle, &session, &row).await?.turn_landed);

    end_reported(&f.handle, &session, seconds_ago(1), "aborted").await?;
    let second = gate(&f.handle, &session, &row).await?;
    assert!(second.turn_landed && second.ended_since_check);
    f.db.cleanup().await
}
