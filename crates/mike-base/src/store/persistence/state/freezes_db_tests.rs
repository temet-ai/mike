use chrono::{TimeDelta, Utc};
use serde_json::json;
use uuid::Uuid;

use super::db_test_support::{isolated, shared};
use super::freezes::FreezeRow;

fn freeze(session: Uuid, machine: Uuid, version: i64, days_ago: i64) -> FreezeRow {
    FreezeRow {
        session_uuid: session,
        machine_uuid: machine,
        boot_id: Some(1),
        version: Some(version),
        toggles: json!({ "steerer": version % 2 == 0 }),
        frozen_at: Utc::now() - TimeDelta::days(days_ago),
    }
}

#[tokio::test]
async fn freeze_rows_first_insert_wins() -> anyhow::Result<()> {
    let (_db, persist) = shared().await?;
    let session = Uuid::new_v4();
    let first = freeze(session, Uuid::new_v4(), 4, 0);
    let second = freeze(session, Uuid::new_v4(), 5, 0);

    assert!(persist.insert_toggle_freeze(&first).await?);
    assert!(!persist.insert_toggle_freeze(&second).await?);

    let stored = persist.load_toggle_freeze(session).await?;
    assert_eq!(
        stored.as_ref().map(|r| r.machine_uuid),
        Some(first.machine_uuid)
    );
    assert_eq!(stored.as_ref().and_then(|r| r.version), Some(4));
    assert_eq!(stored.map(|r| r.toggles), Some(first.toggles.clone()));

    let loaded = persist
        .load_toggle_freezes(first.machine_uuid, Utc::now() - TimeDelta::days(1))
        .await?;
    assert_eq!(loaded.len(), 1);
    assert!(
        persist
            .load_toggle_freezes(second.machine_uuid, Utc::now() - TimeDelta::days(1))
            .await?
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn toggle_freeze_sweep_deletes_only_old_rows() -> anyhow::Result<()> {
    let (db, persist) = isolated().await?;
    let machine = Uuid::new_v4();
    let old: Vec<Uuid> = (0..3).map(|_| Uuid::new_v4()).collect();
    let recent = Uuid::new_v4();
    for session in &old {
        persist
            .insert_toggle_freeze(&freeze(*session, machine, 2, 40))
            .await?;
    }
    persist
        .insert_toggle_freeze(&freeze(recent, machine, 2, 1))
        .await?;
    let horizon = Utc::now() - TimeDelta::days(30);

    assert_eq!(persist.sweep_toggle_freezes(horizon, 2).await?, 2);
    assert_eq!(persist.sweep_toggle_freezes(horizon, 2).await?, 1);
    assert_eq!(persist.sweep_toggle_freezes(horizon, 2).await?, 0);

    for session in &old {
        assert!(persist.load_toggle_freeze(*session).await?.is_none());
    }
    assert!(persist.load_toggle_freeze(recent).await?.is_some());
    db.cleanup().await?;
    Ok(())
}
