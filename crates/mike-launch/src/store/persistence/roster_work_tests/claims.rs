use super::*;
use crate::store::persistence::session_state::turn_ends::TurnEnd;

#[tokio::test]
async fn roster_claim_four_backed_off_sessions_leaves_fifth_eligible() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    for _ in 0..4 {
        let (id, _) = fx.session("interactive").await?;
        sqlx::query!("UPDATE state.session_work SET due_at = now() + interval '1 hour' WHERE session_id = $1", id)
            .execute(fx.persist.pool()).await?;
    }
    let (eligible, _) = fx.session("interactive").await?;
    let claimed = fx.claim(1).await?;
    assert_eq!(claimed.len(), 1);
    assert_eq!(claimed[0].claim.session_id(), eligible);
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_claim_two_executors_serialize_one_subject() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    fx.session("interactive").await?;
    let other = executor(&fx.persist).await?;
    let (left, right) = tokio::join!(
        fx.claim(1),
        fx.persist
            .launch()
            .claim_roster_work(other, RosterWindow { limit: 1, ..WINDOW })
    );
    assert_eq!(left?.len() + right?.len(), 1);
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_claim_slow_session_keeps_other_subject_available() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (slow, _) = fx.session("interactive").await?;
    let first = fx.claim(1).await?;
    assert_eq!(first[0].claim.session_id(), slow);
    let (ready, _) = fx.session("interactive").await?;
    let next = fx.claim(1).await?;
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].claim.session_id(), ready);
    assert_eq!(fx.state(slow).await?.status, "running");
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_claim_disallowed_and_ended_sessions_do_not_fill_batch() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (print, _) = fx.session("print").await?;
    let (ended, _) = fx.session("interactive").await?;
    sqlx::query!("UPDATE sessions.sessions SET ended_at = now() + interval '1 minute', ended_reason = 'released' WHERE id = $1", ended)
        .execute(fx.persist.pool()).await?;
    let (eligible, _) = fx.session("interactive").await?;
    let jobs = fx.claim(1).await?;
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].claim.session_id(), eligible);
    let print_work = sqlx::query_scalar!(
        "SELECT count(*) FROM state.session_work WHERE session_id = $1 AND actor_kind = 'roster_side_call'",
        print
    )
    .fetch_one(fx.persist.pool())
    .await?;
    assert_eq!(print_work, Some(0));
    assert_eq!(fx.state(ended).await?.status, "waiting");
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_failed_subject_retains_backoff_after_reopen() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, _) = fx.session("interactive").await?;
    let jobs = fx.claim(1).await?;
    assert!(
        fx.persist
            .defer_session_work(&jobs[0].claim, "provider failed")
            .await?
    );
    let reopened = PersistHandle::connect(&fx.db.database_url).await?;
    assert!(
        reopened
            .launch()
            .claim_roster_work(fx.executor, WINDOW)
            .await?
            .is_empty()
    );
    let state = fx.state(id).await?;
    assert_eq!(state.attempts, 1);
    assert_eq!(state.retry_reason, "provider failed");
    assert!(state.due_at > Utc::now());
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_claim_historical_calls_leave_live_subject_eligible() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (session_id, _) = fx.session("interactive").await?;
    sqlx::query(
        "INSERT INTO llm.calls (role, model, outcome, session_id, actor)
         SELECT 'session_judge', 'test/model', 'ok', $1, 'rejudge'
         FROM generate_series(1, $2)",
    )
    .bind(session_id)
    .bind(crate::session_state::actors::cap())
    .execute(fx.persist.pool())
    .await?;
    let jobs = fx.claim(1).await?;
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].claim.session_id(), session_id);
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_claim_uncertain_calls_at_cap_leave_other_subject_eligible() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (blocked, _) = fx.session("interactive").await?;
    sqlx::query(
        "INSERT INTO llm.call_admissions (attempt_uuid, limiter_scope, role, provider, session_id, actor)
         SELECT gen_random_uuid(), 'global', 'side_call', 'openrouter', $1, 'roster_side_call'
         FROM generate_series(1, $2)",
    )
    .bind(blocked)
    .bind(crate::session_state::actors::cap())
    .execute(fx.persist.pool())
    .await?;
    let (eligible, _) = fx.session("interactive").await?;
    let jobs = fx.claim(1).await?;
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].claim.session_id(), eligible);
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_reads_the_closing_answer_and_not_what_was_said_on_the_way() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, _) = fx.session("interactive").await?;
    let turn: i64 =
        sqlx::query_scalar("SELECT id FROM memory.operator_turns WHERE session_id = $1")
            .bind(id)
            .fetch_one(fx.persist.pool())
            .await?;
    narrate_turn(fx.persist.pool(), turn).await?;
    fx.ready(id).await?;

    let recent = fx.persist.launch().roster_recent_turns(id, 3, 1500).await?;
    let claimed = fx.claim(1).await?;

    assert_eq!(recent[0].final_text, NARRATED_ANSWER);
    assert_eq!(claimed[0].turns[0].final_text, NARRATED_ANSWER);
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_recent_turns_open_turn_is_read_once_its_end_is_reported() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, uuid) = fx.session("interactive").await?;
    let turn: i64 = sqlx::query_scalar(
        "UPDATE memory.operator_turns SET closed_at = NULL WHERE session_id = $1 RETURNING id",
    )
    .bind(id)
    .fetch_one(fx.persist.pool())
    .await?;
    narrate_turn(fx.persist.pool(), turn).await?;
    let before = fx.persist.launch().roster_recent_turns(id, 3, 1500).await?;
    assert!(before.is_empty());

    let at = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(fx.persist.pool())
        .await?;
    let end = TurnEnd {
        at,
        outcome: Some("answer".to_owned()),
        duration_ms: None,
    };
    fx.persist.record_turn_end(uuid, end).await?;

    let recent = fx.persist.launch().roster_recent_turns(id, 3, 1500).await?;
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].final_text, NARRATED_ANSWER);
    fx.db.cleanup().await
}
