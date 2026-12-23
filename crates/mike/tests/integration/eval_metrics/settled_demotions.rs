use mike::store::persistence::eval_metrics::{AlarmKind, Firing};
use mike::store::persistence::eval_repo::EvalPersist as _;

use crate::turn_facts::{Fixture, fixture};

async fn raise(f: &Fixture, subject: &str) -> anyhow::Result<()> {
    let firing = Firing {
        kind: AlarmKind::SteerQuestionDemoted,
        subject: subject.to_owned(),
        detail: serde_json::json!({}),
    };
    f.handle
        .eval()
        .apply_alarm_pass(&[], &[firing], i32::MAX)
        .await?;
    Ok(())
}

async fn switch(f: &Fixture, steerer: &str, enabled: bool) -> anyhow::Result<()> {
    let changed = sqlx::query(
        "UPDATE steering.steerers SET enabled = $2 WHERE name = $1 AND deleted_at IS NULL",
    )
    .bind(steerer)
    .bind(enabled)
    .execute(f.handle.pool())
    .await?;
    anyhow::ensure!(changed.rows_affected() == 1, "no steerer {steerer}");
    Ok(())
}

#[tokio::test]
async fn demotion_alarm_closes_once_its_steerer_is_on_again_or_gone() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    switch(&f, "refocus", false).await?;
    raise(&f, "steerer/refocus").await?;
    raise(&f, "steerer/verifier").await?;

    let gone = f.handle.eval().clear_settled_demotions().await?;
    assert_eq!(gone, ["steerer/verifier"]);

    switch(&f, "refocus", true).await?;
    let on_again = f.handle.eval().clear_settled_demotions().await?;
    assert_eq!(on_again, ["steerer/refocus"]);
    assert!(f.handle.eval().clear_settled_demotions().await?.is_empty());
    Ok(())
}
