use super::outcome_sync_support_tests::{Env, NewRecord};

#[tokio::test]
async fn request_linked_points_get_no_turn_reaction_label() -> anyhow::Result<()> {
    let Some(env) = Env::boot(2).await? else {
        return Ok(());
    };
    let turns = env.turns().await?;
    env.set_outcome(turns[0].id, "accepted", "operator").await?;
    env.set_outcome(turns[1].id, "corrected", "judge").await?;
    let mut accepted = NewRecord::new("directive", "chosen");
    accepted.session_id = Some(env.session_id);
    accepted.request_id = Some(turns[0].start_request_id);
    let mut corrected = NewRecord::new("diagnostic_phrase", "skipped");
    corrected.request_id = Some(turns[1].start_request_id);
    let (a, c) = (env.record(accepted).await?, env.record(corrected).await?);
    assert_eq!(env.sync().await?, 0);
    assert!(env.labels(a).await?.is_empty());
    assert!(env.labels(c).await?.is_empty());
    env.finish().await
}

#[tokio::test]
async fn directive_with_nothing_applied_or_no_real_turn_label_gets_no_label() -> anyhow::Result<()>
{
    let Some(env) = Env::boot(3).await? else {
        return Ok(());
    };
    let turns = env.turns().await?;
    env.set_outcome(turns[0].id, "accepted", "operator").await?;
    env.set_outcome(turns[1].id, "accepted", "no_verdict")
        .await?;
    let mut unapplied = NewRecord::new("directive", "none");
    unapplied.operator_turn_id = Some(turns[0].id);
    let mut unsourced = NewRecord::new("directive", "chosen");
    unsourced.operator_turn_id = Some(turns[1].id);
    let mut unknown = NewRecord::new("directive", "chosen");
    unknown.operator_turn_id = Some(turns[2].id);
    let ids = [
        env.record(unapplied).await?,
        env.record(unsourced).await?,
        env.record(unknown).await?,
    ];
    assert_eq!(env.sync().await?, 0);
    for id in ids {
        assert!(env.labels(id).await?.is_empty());
    }
    env.finish().await
}
