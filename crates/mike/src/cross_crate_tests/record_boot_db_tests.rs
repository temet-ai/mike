use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::machine_identity::MachineIdentity;
use crate::serve::state_boot::{BootLoad, record_boot, spawn_writer};
use crate::state::AppState;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};

async fn state_on_db(smoke_run: bool) -> anyhow::Result<(AppState, TestDbHandle)> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let mut config = ProxyConfig::try_parse_from([
        "mike",
        "--proxy-listen-addr",
        "127.0.0.1:0",
        "--inspect-listen-addr",
        "127.0.0.1:0",
        "--persist-enabled",
        "1",
        "--database-url",
        &db.database_url,
    ])?;
    config.smoke_run = smoke_run;
    config.instance_id = "record-boot-test".to_owned();
    config.boot_generation = Uuid::new_v4().to_string();
    Ok((AppState::new(config).await?, db))
}

fn boot(machine: Uuid) -> BootLoad {
    BootLoad {
        open_links: serde_json::json!([{
            "link": "decisions",
            "open_until": "2026-12-08T10:00:00Z",
            "cooldown_ms": 60_000
        }]),
        load_ms: 12,
        machine: Some(MachineIdentity {
            machine_uuid: machine,
            machine_name: "record-boot-test".to_owned(),
        }),
    }
}

async fn boots_of(state: &AppState, machine: Uuid) -> anyhow::Result<i64> {
    let persist = state
        .persist()
        .ok_or_else(|| anyhow::anyhow!("persist enabled"))?;
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM state.boots WHERE machine_uuid = $1")
            .bind(machine)
            .fetch_one(&persist.pool)
            .await?,
    )
}

#[tokio::test]
async fn record_boot_writes_one_row() -> anyhow::Result<()> {
    let (state, _db) = state_on_db(false).await?;
    let machine = Uuid::new_v4();
    let Some(id) = record_boot(&state, &boot(machine)).await else {
        anyhow::bail!("the boot row was not written");
    };
    assert_eq!(boots_of(&state, machine).await?, 1);
    let persist = state
        .persist()
        .ok_or_else(|| anyhow::anyhow!("persist enabled"))?;
    let row: (
        String,
        uuid::Uuid,
        String,
        String,
        Option<i64>,
        serde_json::Value,
        i32,
    ) = sqlx::query_as(
        "SELECT instance_id, boot_generation, build_sha, db_tier, migration_version,
                    open_links, boot_load_ms
               FROM state.boots WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&persist.pool)
    .await?;
    assert_eq!(row.0, "record-boot-test");
    assert_eq!(row.1.to_string(), state.config().boot_generation);
    assert_eq!(row.2, crate::change_log::current_build().sha);
    assert_eq!(row.3, "shared");
    assert!(row.4.is_some_and(|version| version >= 20_261_208_090_000));
    assert_eq!(row.5[0]["link"], "decisions");
    assert_eq!(row.6, 12);
    Ok(())
}

#[tokio::test]
async fn record_boot_skips_smoke_run() -> anyhow::Result<()> {
    let (state, _db) = state_on_db(true).await?;
    let machine = Uuid::new_v4();
    let load = boot(machine);
    assert_eq!(record_boot(&state, &load).await, None);
    spawn_writer(&state, &load, None);
    crate::state_store::queue().put(
        crate::state_store::RowKey::WorkerMemo {
            worker: "supply_verdict".to_owned(),
            key: "smoke".to_owned(),
        },
        crate::state_store::RowValue::Delete,
    );
    assert!(crate::state_store::queue().is_empty());
    assert_eq!(boots_of(&state, machine).await?, 0);
    Ok(())
}
