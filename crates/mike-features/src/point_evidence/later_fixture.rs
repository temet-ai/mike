use super::blind_fixture::without_triggers;
use crate::store::persistence::PersistHandle;

pub(super) async fn seed(persist: &PersistHandle) -> anyhow::Result<()> {
    let mut tx = persist.pool().begin().await?;
    without_triggers(&mut tx).await?;
    sqlx::query(include_str!(
        "../../tests/fixtures/point_evidence_later.sql"
    ))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
