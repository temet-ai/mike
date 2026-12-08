use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use super::db_test_support::{Boot, boot, machine, shared};
use super::dependencies::DependencyRow;
use crate::store::persistence::PersistHandle;

async fn ledger_max(persist: &PersistHandle) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations WHERE success")
            .fetch_one(persist.pool())
            .await?,
    )
}

#[tokio::test]
async fn mike_now_reports_ledger_ahead_of_binary() -> anyhow::Result<()> {
    let (_db, persist) = shared().await?;
    let ledger = ledger_max(&persist).await?;
    let behind = machine(&persist).await?;
    let level = machine(&persist).await?;
    for (machine, version) in [(behind, ledger - 1), (level, ledger)] {
        boot(
            &persist,
            &Boot {
                machine,
                started_secs_ago: 60.0,
                beaten_secs_ago: Some(5.0),
                known_roles: Some(&[]),
                migration_version: Some(version),
            },
        )
        .await?;
    }

    let scope = Uuid::new_v4().simple().to_string();
    let now = Utc::now();
    persist
        .upsert_dependency(
            behind,
            &DependencyRow {
                dependency: "openrouter_credit".to_owned(),
                scope: scope.clone(),
                condition: "out_of_credit".to_owned(),
                since: now,
                detail: json!({}),
                affects_sessions: true,
                checked_at: now,
            },
        )
        .await?;

    let behind_rows = persist.read_mike_now(Some(behind)).await?;
    assert_eq!(behind_rows.len(), 1);
    assert_eq!(behind_rows[0].ledger_max, Some(ledger));
    assert_eq!(behind_rows[0].binary_migration_max, Some(ledger - 1));
    assert_eq!(behind_rows[0].ledger_ahead, Some(true));
    assert!(behind_rows[0].up);
    let credit = &behind_rows[0].dependencies[0];
    assert_eq!(credit["scope"], json!(scope));
    assert_eq!(credit["condition"], json!("out_of_credit"));
    assert_eq!(credit["effective"], json!("out_of_credit"));
    assert_eq!(behind_rows[0].links, json!([]));

    let level_rows = persist.read_mike_now(Some(level)).await?;
    assert_eq!(level_rows.len(), 1);
    assert_eq!(level_rows[0].ledger_ahead, Some(false));
    Ok(())
}
