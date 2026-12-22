use chrono::Utc;

use mike::store::persistence::rehydrate::fetch_session_head;

use crate::store::rehydrate::support::{
    SeedRequest, seed_project, seed_request, seed_request_with_status, seed_session, shared_pool,
    unique,
};

#[tokio::test]
async fn fetch_session_head_derives_last_status_live_not_from_stale_cache() -> anyhow::Result<()> {
    let Some(pool) = shared_pool().await? else {
        return Ok(());
    };
    let project_id = seed_project(&pool, &unique("session-head-proj")).await?;

    let in_flight_session = seed_session(&pool, uuid::Uuid::new_v4(), project_id).await?;
    sqlx::query!(
        "UPDATE sessions.sessions SET last_status = 'Pending' WHERE id = $1",
        in_flight_session,
    )
    .execute(&pool)
    .await?;
    seed_request_with_status(&pool, in_flight_session, project_id, "pending", None, None).await?;

    let complete_session = seed_session(&pool, uuid::Uuid::new_v4(), project_id).await?;
    sqlx::query!(
        "UPDATE sessions.sessions SET last_status = 'Pending' WHERE id = $1",
        complete_session,
    )
    .execute(&pool)
    .await?;
    seed_request_with_status(
        &pool,
        complete_session,
        project_id,
        "complete",
        Some(Utc::now()),
        None,
    )
    .await?;

    let error_session = seed_session(&pool, uuid::Uuid::new_v4(), project_id).await?;
    sqlx::query!(
        "UPDATE sessions.sessions SET last_status = 'Pending' WHERE id = $1",
        error_session,
    )
    .execute(&pool)
    .await?;
    seed_request_with_status(
        &pool,
        error_session,
        project_id,
        "error",
        Some(Utc::now()),
        Some("aborted: cleanup-on-drop before terminal event"),
    )
    .await?;

    let in_flight_head = fetch_session_head(&pool, in_flight_session)
        .await?
        .ok_or_else(|| anyhow::anyhow!("in-flight session must have a head row"))?;
    assert_eq!(
        in_flight_head.last_status.as_deref(),
        Some("Pending"),
        "genuinely non-terminal request must still read Pending"
    );

    let complete_head = fetch_session_head(&pool, complete_session)
        .await?
        .ok_or_else(|| anyhow::anyhow!("completed session must have a head row"))?;
    assert_eq!(
        complete_head.last_status.as_deref(),
        Some("Complete"),
        "completed request must not read the stale Pending cache"
    );

    let error_head = fetch_session_head(&pool, error_session)
        .await?
        .ok_or_else(|| anyhow::anyhow!("errored session must have a head row"))?;
    assert_eq!(
        error_head.last_status.as_deref(),
        Some("Error: aborted: cleanup-on-drop before terminal event"),
        "terminated-with-error request must surface as Error, never Pending — issue #142"
    );

    pool.close().await;
    Ok(())
}

#[tokio::test]
async fn fetch_session_head_program_run_session_is_named_after_its_brief() -> anyhow::Result<()> {
    let Some(pool) = shared_pool().await? else {
        return Ok(());
    };
    let project_id = seed_project(&pool, &unique("session-head-brief")).await?;
    let session = seed_session(&pool, uuid::Uuid::new_v4(), project_id).await?;
    let brief = "TemeT: build the plan for #12";
    let request = seed_request(
        &pool,
        SeedRequest {
            session_id_fk: session,
            project_id,
            model: None,
            turn_origin: "primary_first",
            created_at: Utc::now(),
            agent_instance_id: None,
            human_prompt: brief,
        },
    )
    .await?;
    sqlx::query(
        "WITH turn AS (
             INSERT INTO memory.operator_turns
                 (session_id, project_id, start_request_id, end_request_id, opened_by, user_prompt)
             VALUES ($1, $2, $3, $3, 'launcher', $4))
         INSERT INTO prompt_kinds.classifications (request_id, session_id, kind_id, rule)
         SELECT $3, $1, k.id, 'a' FROM prompt_kinds.kinds k WHERE k.code = 'launcher-prompt'",
    )
    .bind(session)
    .bind(project_id)
    .bind(request)
    .bind(brief)
    .execute(&pool)
    .await?;
    let head = fetch_session_head(&pool, session)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the session has no head"))?;
    assert_eq!(head.originating_operator_prompt.as_deref(), Some(brief));
    Ok(())
}
