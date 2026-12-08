use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::Notify;
use uuid::Uuid;

use super::*;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

async fn isolated() -> anyhow::Result<(TestDbHandle, PersistHandle, Uuid)> {
    let Some(factory) = TestDb::bootstrap().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let db = factory.acquire_isolated().await?;
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = machine(&persist).await?;
    persist.set_host_machine(machine);
    Ok((db, persist, machine))
}

async fn machine(persist: &PersistHandle) -> anyhow::Result<Uuid> {
    let machine = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO projects.machines (machine_uuid, name, host_name) VALUES ($1, $2, $2)",
    )
    .bind(machine)
    .bind(format!("m-{}", machine.simple()))
    .execute(&persist.pool)
    .await?;
    Ok(machine)
}

const SOURCE: &str = r#"{"kind":"internal"}"#;

async fn shared(persist: &PersistHandle, key: &str, value: Value) -> anyhow::Result<()> {
    persist
        .upsert_setting_with_source(key, &value, SOURCE)
        .await?;
    Ok(())
}

async fn own(
    persist: &PersistHandle,
    machine: Uuid,
    key: &str,
    value: Value,
) -> anyhow::Result<()> {
    persist
        .upsert_machine_setting_with_source(key, machine, &value, SOURCE)
        .await?;
    Ok(())
}

struct HoldFirst {
    held: AtomicBool,
    entered: Notify,
    release: Notify,
}

impl SettingsFinish for HoldFirst {
    fn finish<'a>(
        &'a self,
        overlay: SettingsOverlay,
        _rows: &'a [(String, Value)],
        _cause: &'a ReloadCause,
    ) -> BoxFuture<'a, SettingsOverlay> {
        Box::pin(async move {
            if !self.held.swap(true, Ordering::SeqCst) {
                self.entered.notify_one();
                self.release.notified().await;
            }
            overlay
        })
    }
}

#[tokio::test]
async fn older_reload_never_displaces_newer_snapshot() -> anyhow::Result<()> {
    let (_db, persist, _machine) = isolated().await?;
    let in_force = InForce::default();
    let hold = Arc::new(HoldFirst {
        held: AtomicBool::new(false),
        entered: Notify::new(),
        release: Notify::new(),
    });
    in_force.install_finish(hold.clone());
    let older = {
        let (in_force, persist) = (in_force.clone(), persist.clone());
        tokio::spawn(async move { in_force.reload(&persist, ReloadCause::Reload).await })
    };
    hold.entered.notified().await;
    let before = persist.settings_generation().await?;
    shared(&persist, "probe.limit", json!(7)).await?;
    let newer = in_force.reload(&persist, ReloadCause::Reload).await?;
    assert_eq!(newer, Some(before + 1));
    hold.release.notify_one();
    assert_eq!(older.await??, None);
    assert_eq!(in_force.version(), Some(before + 1));
    assert_eq!(in_force.load().rows.get("probe.limit"), Some(&json!(7)));
    Ok(())
}

#[tokio::test]
async fn shared_write_masked_by_override_moves_version_not_value() -> anyhow::Result<()> {
    let (_db, persist, machine) = isolated().await?;
    own(&persist, machine, "probe.limit", json!(3)).await?;
    let in_force = InForce::default();
    let first = in_force.reload(&persist, ReloadCause::Startup).await?;
    shared(&persist, "probe.limit", json!(9)).await?;
    let second = in_force.reload(&persist, ReloadCause::Reload).await?;
    assert!(second > first);
    assert_eq!(in_force.load().rows.get("probe.limit"), Some(&json!(3)));
    Ok(())
}

#[tokio::test]
async fn other_machine_override_moves_version_not_value() -> anyhow::Result<()> {
    let (_db, persist, _machine) = isolated().await?;
    let other = machine(&persist).await?;
    shared(&persist, "probe.limit", json!(5)).await?;
    let in_force = InForce::default();
    let first = in_force.reload(&persist, ReloadCause::Startup).await?;
    own(&persist, other, "probe.limit", json!(1)).await?;
    let second = in_force.reload(&persist, ReloadCause::Reload).await?;
    assert!(second > first);
    assert_eq!(in_force.load().rows.get("probe.limit"), Some(&json!(5)));
    Ok(())
}

#[tokio::test]
async fn restart_only_setting_shows_pending_until_restart() -> anyhow::Result<()> {
    let (_db, persist, _machine) = isolated().await?;
    shared(&persist, "log_format", json!("pretty")).await?;
    let running = InForce::default();
    running.reload(&persist, ReloadCause::Startup).await?;
    shared(&persist, "log_format", json!("json")).await?;
    running.reload(&persist, ReloadCause::Reload).await?;
    let now = running.load();
    assert_eq!(
        now.applied_at_boot.get("log_format"),
        Some(&json!("pretty"))
    );
    assert_eq!(now.restart_pending(), vec!["log_format".to_owned()]);
    let restarted = InForce::default();
    restarted.reload(&persist, ReloadCause::Startup).await?;
    let after = restarted.load();
    assert_eq!(
        after.applied_at_boot.get("log_format"),
        Some(&json!("json"))
    );
    assert!(after.restart_pending().is_empty());
    Ok(())
}
