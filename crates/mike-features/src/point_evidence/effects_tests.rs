use chrono::{Duration, Utc};

use super::confirm_effects;
use crate::store::persistence::test_support::acquire_ephemeral_db;

#[tokio::test]
async fn an_effect_is_confirmed_only_by_the_row_that_holds_its_answer() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let mut tx = persist.pool().begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(include_str!("effects_fixture.sql"))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let since = Utc::now() - Duration::days(2);
    assert_eq!(confirm_effects(&persist, since).await?, 4);
    assert_eq!(confirm_effects(&persist, since).await?, 0);
    let confirmed: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, receipt FROM decisions.effects WHERE status = 'delivered' ORDER BY id",
    )
    .fetch_all(persist.pool())
    .await?;
    let expected = [
        (1, "session_verdict:11"),
        (2, "session_verdict:12"),
        (3, "session_verdict:13"),
        (8, "response_cut:801"),
    ];
    assert_eq!(
        confirmed,
        expected.map(|(id, receipt)| (id, receipt.to_owned()))
    );
    persist.pool().close().await;
    db.cleanup().await
}
