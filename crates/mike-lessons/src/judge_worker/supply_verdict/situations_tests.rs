use super::super::{Pass, Tick};
use super::refresh;
use crate::analysis::EmbeddingService;
use crate::analysis::embeddings::EmbeddingConfig;
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;

fn service(model: &str) -> EmbeddingService {
    EmbeddingService::new(&EmbeddingConfig {
        enabled: true,
        url: "http://127.0.0.1:9".to_owned(),
        model: model.to_owned(),
        ..EmbeddingConfig::default()
    })
}

async fn reach_after(
    f: &SituationFixture,
    model: &str,
    mut tick: Tick,
) -> anyhow::Result<Vec<(i64, i64, i32, i32, String)>> {
    refresh(&service(model), &f.handle, &mut tick).await;
    if let Tick::Ran(pass) = &tick {
        anyhow::ensure!(!pass.database_failed, "refresh failed: {:?}", pass.error);
    }
    Ok(sqlx::query_as(
        "SELECT lesson_id, supplied, used_n, not_used_n, reach
           FROM state.lesson_situation_reach ORDER BY lesson_id",
    )
    .fetch_all(f.handle.pool())
    .await?)
}

#[tokio::test]
async fn lesson_situation_reach_lists_never_supplied_never_used_and_indistinct()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let never_supplied = f.lesson("never supplied").await?;
    let never_used = f.lesson("never used").await?;
    let indistinct = f.lesson("used and not used in the same state").await?;
    let placed = f.lesson("used in another state").await?;
    for _ in 0..3 {
        f.judged(never_used, 0, "ignored", None).await?;
        f.judged(never_used, 4, "not_applicable", None).await?;
        f.judged(indistinct, 4, "used", None).await?;
        f.judged(indistinct, 4, "ignored", None).await?;
        f.judged(placed, 4, "used", None).await?;
        f.judged(placed, 0, "ignored", None).await?;
    }
    let expired = f.lesson("expired").await?;
    sqlx::query("UPDATE memory.lessons SET expires_at = now() - interval '1 hour' WHERE id = $1")
        .bind(expired)
        .execute(f.handle.pool())
        .await?;

    let ran = Tick::Ran(Pass::default());
    let off_record = reach_after(&f, "a-model-off-record", ran.clone()).await?;
    let without_a_pass = reach_after(&f, &f.model, Tick::NoClient).await?;
    for rows in [off_record, without_a_pass] {
        assert!(rows.iter().all(|row| (row.2, row.3) == (0, 0)), "{rows:?}");
    }

    let rows = reach_after(&f, &f.model, ran).await?;
    assert_eq!(
        rows,
        vec![
            (never_supplied, 0, 0, 0, "never_supplied".to_owned()),
            (never_used, 6, 0, 6, "never_used".to_owned()),
            (indistinct, 6, 3, 3, "indistinct".to_owned()),
            (placed, 6, 3, 3, "placed".to_owned()),
        ]
    );
    f.db.cleanup().await
}
