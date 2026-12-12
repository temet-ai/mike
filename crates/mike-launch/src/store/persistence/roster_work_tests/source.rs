use super::*;

#[tokio::test]
async fn roster_source_duplicate_update_keeps_same_generation() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, _) = fx.session("interactive").await?;
    let before = fx.state(id).await?.pending_generation;
    sqlx::query!("UPDATE memory.operator_turns SET final_assistant_text = final_assistant_text WHERE session_id = $1", id)
        .execute(fx.persist.pool()).await?;
    assert_eq!(fx.state(id).await?.pending_generation, before);
    fx.changed(id, "New evidence").await?;
    assert_eq!(fx.state(id).await?.pending_generation, before + 1);
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_source_rollback_does_not_enqueue_a_generation() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, _) = fx.session("interactive").await?;
    let before = fx.state(id).await?.pending_generation;
    let mut tx = fx.persist.pool().begin().await?;
    sqlx::query!("UPDATE memory.operator_turns SET final_assistant_text = 'rolled back input' WHERE session_id = $1", id)
        .execute(&mut *tx).await?;
    tx.rollback().await?;
    assert_eq!(fx.state(id).await?.pending_generation, before);
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_source_new_evidence_resumes_exhausted_work() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, _) = fx.session("interactive").await?;
    sqlx::query!("UPDATE state.session_work SET status = 'failed', attempts = 8, retry_reason = 'exhausted' WHERE session_id = $1", id)
        .execute(fx.persist.pool()).await?;
    let before = fx.state(id).await?.pending_generation;
    fx.changed(id, "Different evidence").await?;
    let after = fx.state(id).await?;
    assert_eq!(after.pending_generation, before + 1);
    assert_eq!(after.attempts, 0);
    assert_eq!(after.status, "pending");
    assert_eq!(after.processed_generation, 0);
    fx.db.cleanup().await
}
