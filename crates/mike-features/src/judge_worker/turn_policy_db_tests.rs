use super::ownership_test_support::Fixture;

#[tokio::test]
async fn turn_judge_skips_ask_kit_session() -> anyhow::Result<()> {
    let Some(f) = Fixture::new(1).await? else {
        return Ok(());
    };
    sqlx::query(
        "UPDATE sessions.sessions SET kind = 'ask_kit', kind_rule = 'ask_kit_cwd'
          WHERE id IN (SELECT session_id FROM memory.operator_turns WHERE id = ANY($1))",
    )
    .bind(&f.turns)
    .execute(f.persist.pool())
    .await?;

    let run = f.judge_turns(&f.persist, &f.turns).await?;

    assert_eq!(run.promoted, 0);
    assert_eq!(f.model.calls(), 0);
    assert_eq!(f.verdict_count().await?, 0);
    f.cleanup().await
}
