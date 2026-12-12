use super::*;
use crate::store::persistence::session_goals::SetSessionIdentity;

#[tokio::test]
async fn roster_completion_new_generation_during_run_stays_pending() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, uuid) = fx.session("interactive").await?;
    let jobs = fx.claim(1).await?;
    let first = &jobs[0];
    fx.changed(id, "New response while the first call runs")
        .await?;
    assert!(fx.complete(first, "First assessment").await?);
    let state = fx.state(id).await?;
    assert_eq!(state.processed_generation, first.claim.generation);
    assert_eq!(state.pending_generation, first.claim.generation + 1);
    assert_eq!(state.status, "pending");
    fx.ready(id).await?;
    let next = fx.claim(1).await?;
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].claim.generation, first.claim.generation + 1);
    assert_eq!(
        next[0].turns[0].final_text,
        "New response while the first call runs"
    );
    let updated = fx.complete_result(&next[0], "Updated assessment").await?;
    assert!(updated.committed && updated.updated);
    let stale = fx.complete_result(&next[0], "Duplicate assessment").await?;
    assert!(!stale.committed && !stale.updated);
    let Some(goal) = fx.persist.launch().get_session_goal(uuid).await? else {
        anyhow::bail!("goal missing");
    };
    assert_eq!(goal.goal, "Updated assessment");
    assert_eq!(fx.state(id).await?.status, "waiting");
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_completion_expired_claim_is_recovered_and_old_fence_rejected() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let (id, uuid) = fx.session("interactive").await?;
    let jobs = fx.claim(1).await?;
    let old = &jobs[0];
    sqlx::query!("UPDATE state.session_work SET claim_expires_at = now() - interval '1 second' WHERE id = $1", old.claim.id)
        .execute(fx.persist.pool()).await?;
    assert!(!fx.complete(old, "Late old output").await?);
    fx.persist.recover_session_work("roster_side_call").await?;
    let recovered = fx.state(id).await?;
    assert_eq!(recovered.retry_reason, "claim_expired_uncertain");
    assert!(recovered.due_at > Utc::now());
    assert!(fx.claim(1).await?.is_empty());
    fx.ready(id).await?;
    let next = fx.claim(1).await?;
    assert!(next[0].claim.fence > old.claim.fence);
    assert!(!fx.complete(old, "Stale output").await?);
    assert!(fx.complete(&next[0], "Current output").await?);
    let Some(goal) = fx.persist.launch().get_session_goal(uuid).await? else {
        anyhow::bail!("goal missing");
    };
    assert_eq!(goal.goal, "Current output");
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_completion_operator_edit_during_call_is_preserved() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, uuid) = fx.session("interactive").await?;
    let jobs = fx.claim(1).await?;
    fx.persist
        .launch()
        .set_session_goal(SetSessionIdentity {
            session_uuid: uuid,
            display_name: Some("operator-name"),
            role: Some("reviewer"),
            goal: Some("Operator goal"),
            next_steps: Some("Operator next step"),
            instructions: Some("Operator instructions"),
            set_by: "operator",
        })
        .await?;
    let preserved = fx.complete_result(&jobs[0], "Old model assessment").await?;
    assert!(preserved.committed);
    assert!(!preserved.updated);
    let Some(goal) = fx.persist.launch().get_session_goal(uuid).await? else {
        anyhow::bail!("goal missing");
    };
    assert_eq!(goal.goal, "Operator goal");
    assert_eq!(goal.next_steps, "Operator next step");
    assert_eq!(goal.display_name.as_deref(), Some("operator-name"));
    assert_eq!(goal.instructions.as_deref(), Some("Operator instructions"));
    assert_eq!(goal.role.as_deref(), Some("reviewer"));
    assert_eq!(fx.state(id).await?.status, "waiting");
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_completion_existing_operator_goal_and_name_remain_owned() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, uuid) = fx.session("interactive").await?;
    fx.persist
        .launch()
        .set_session_goal(SetSessionIdentity {
            session_uuid: uuid,
            display_name: Some("chosen-name"),
            role: None,
            goal: Some("Keep the operator goal"),
            next_steps: None,
            instructions: Some("Keep instructions"),
            set_by: "operator",
        })
        .await?;
    fx.changed(id, "New work after the explicit goal").await?;
    fx.ready(id).await?;
    let jobs = fx.claim(1).await?;
    assert!(fx.complete(&jobs[0], "Model replacement").await?);
    let Some(goal) = fx.persist.launch().get_session_goal(uuid).await? else {
        anyhow::bail!("goal missing");
    };
    assert_eq!(goal.goal, "Keep the operator goal");
    assert_eq!(goal.display_name.as_deref(), Some("chosen-name"));
    assert_eq!(goal.instructions.as_deref(), Some("Keep instructions"));
    assert_eq!(goal.next_steps, "Continue this session");
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_completion_unfenced_old_writer_is_rejected_during_rollout() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, uuid) = fx.session("interactive").await?;
    let jobs = fx.claim(1).await?;
    assert!(
        !legacy_write(
            &fx.persist,
            SideCallRoster {
                session_id: id,
                read_through: Utc::now(),
                goal: "Old binary goal",
                next_steps: "Old binary steps",
                display_name: "old-name",
            }
        )
        .await?
    );
    assert!(fx.persist.launch().get_session_goal(uuid).await?.is_none());
    assert!(fx.complete(&jobs[0], "Fenced goal").await?);
    assert!(
        !legacy_write(
            &fx.persist,
            SideCallRoster {
                session_id: id,
                read_through: Utc::now(),
                goal: "Late old binary goal",
                next_steps: "Late old steps",
                display_name: "late-old-name",
            }
        )
        .await?
    );
    let Some(goal) = fx.persist.launch().get_session_goal(uuid).await? else {
        anyhow::bail!("goal missing");
    };
    assert_eq!(goal.goal, "Fenced goal");
    fx.db.cleanup().await
}

async fn legacy_write(
    persist: &crate::store::persistence::PersistHandle,
    roster: SideCallRoster<'_>,
) -> Result<bool, crate::store::persistence::PersistError> {
    let result = sqlx::query!(
        r#"INSERT INTO sessions.session_goals
                   (session_id, goal, next_steps, set_by, display_name, goal_source, updated_at)
               VALUES ($1, $2, $3, $5, NULLIF($4, ''), $5, now())
               ON CONFLICT (session_id) DO UPDATE
                   SET goal         = CASE WHEN btrim(sessions.session_goals.goal) = ''
                                             OR sessions.session_goals.goal_source = $5
                                           THEN excluded.goal
                                           ELSE sessions.session_goals.goal END,
                       goal_source  = CASE WHEN btrim(sessions.session_goals.goal) = ''
                                             OR sessions.session_goals.goal_source = $5
                                           THEN $5
                                           ELSE sessions.session_goals.goal_source END,
                       next_steps   = excluded.next_steps,
                       display_name = COALESCE(NULLIF(sessions.session_goals.display_name, ''),
                                               excluded.display_name),
                       set_by       = $5,
                       updated_at   = now()
                 WHERE sessions.session_goals.updated_at < $6"#,
        roster.session_id,
        roster.goal,
        roster.next_steps,
        roster.display_name,
        crate::store::persistence::roster_side_call::SIDE_CALL_SOURCE,
        roster.read_through,
    )
    .execute(persist.pool())
    .await?;
    Ok(result.rows_affected() == 1)
}
