use std::future::Future;

use serde_json::json;
use uuid::Uuid;

use super::db_test_support::isolated;
use crate::store::persistence::{PersistError, PersistHandle};

const SOURCE: &str = r#"{"via":"api","actor":"test"}"#;
const KEY: &str = "test.generation_probe";
const TOGGLE: &str = "test_generation_probe";

async fn moved_by<T>(
    persist: &PersistHandle,
    write: impl Future<Output = Result<T, PersistError>>,
) -> anyhow::Result<(T, i64)> {
    let before = persist.settings_generation().await?;
    let out = write.await?;
    Ok((out, persist.settings_generation().await? - before))
}

async fn settings_writes(persist: &PersistHandle) -> anyhow::Result<()> {
    let (_, moved) = moved_by(
        persist,
        persist.upsert_setting_with_source(KEY, &json!(1), SOURCE),
    )
    .await?;
    assert_eq!(moved, 1);
    let (ids, moved) = moved_by(
        persist,
        persist.upsert_setting_with_source(KEY, &json!(1), SOURCE),
    )
    .await?;
    assert_eq!((ids.len(), moved), (0, 0));
    let (ids, moved) = moved_by(
        persist,
        persist.upsert_setting_with_source(KEY, &json!(2), SOURCE),
    )
    .await?;
    assert_eq!((ids.len(), moved), (1, 1));
    Ok(())
}

async fn machine_upserts(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<()> {
    let (a, b) = (json!("a"), json!("b"));
    let write = |value| persist.upsert_machine_setting_with_source(KEY, machine, value, SOURCE);
    let (_, moved) = moved_by(persist, write(&a)).await?;
    assert_eq!(moved, 1);
    let (ids, moved) = moved_by(persist, write(&a)).await?;
    assert_eq!((ids.len(), moved), (0, 0));
    let (_, moved) = moved_by(persist, write(&b)).await?;
    assert_eq!(moved, 1);
    Ok(())
}

async fn absent_machine_delete(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<()> {
    let (deleted, moved) = moved_by(
        persist,
        persist.delete_machine_setting_with_source("test.absent_probe", machine, SOURCE),
    )
    .await?;
    assert_eq!((deleted, moved), (false, 0));
    Ok(())
}

async fn toggle_upserts(persist: &PersistHandle) -> anyhow::Result<()> {
    let write = |enabled| persist.upsert_feature_toggle_with_source(TOGGLE, enabled, SOURCE);
    let (_, moved) = moved_by(persist, write(true)).await?;
    assert_eq!(moved, 1);
    let (ids, moved) = moved_by(persist, write(true)).await?;
    assert_eq!((ids.len(), moved), (0, 0));
    let (_, moved) = moved_by(persist, write(false)).await?;
    assert_eq!(moved, 1);
    Ok(())
}

async fn toggle_operator_set_flip(persist: &PersistHandle) -> anyhow::Result<()> {
    sqlx::query("UPDATE config.feature_toggles SET operator_set = false WHERE key = $1")
        .bind(TOGGLE)
        .execute(persist.pool())
        .await?;
    let (ids, moved) = moved_by(
        persist,
        persist.upsert_feature_toggle_with_source(TOGGLE, false, SOURCE),
    )
    .await?;
    assert_eq!((ids.len(), moved), (1, 1));
    Ok(())
}

#[tokio::test]
async fn equal_write_does_not_bump_generation() -> anyhow::Result<()> {
    let (db, persist) = isolated().await?;
    let machine = Uuid::new_v4();
    settings_writes(&persist).await?;
    machine_upserts(&persist, machine).await?;
    absent_machine_delete(&persist, machine).await?;
    toggle_upserts(&persist).await?;
    toggle_operator_set_flip(&persist).await?;
    db.cleanup().await?;
    Ok(())
}
