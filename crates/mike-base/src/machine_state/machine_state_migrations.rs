use uuid::Uuid;

use super::join::join_as;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

const DEAD_LEASES_MIGRATION: &str =
    include_str!("../store/persistence/migrations/20261209100006_dead_worker_leases.sql");
const DEAD_LEASES_DELETE: &str =
    "DELETE FROM llm.worker_leases WHERE role IN ('compressor_loop', 'wright_repair');";

async fn isolated() -> anyhow::Result<Option<(TestDbHandle, PersistHandle)>> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    let db = factory.acquire_isolated().await?;
    let persist = PersistHandle::connect(&db.database_url).await?;
    Ok(Some((db, persist)))
}

async fn seed(persist: &PersistHandle, host: &str) -> anyhow::Result<Uuid> {
    let machine = Uuid::new_v4();
    join_as(&persist.clone().as_machine(machine), machine, host, &[]).await?;
    Ok(machine)
}

async fn name_of(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<(String, String)> {
    Ok(
        sqlx::query_as("SELECT name, name_source FROM projects.machines WHERE machine_uuid = $1")
            .bind(machine)
            .fetch_one(persist.pool())
            .await?,
    )
}

async fn version_of(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT version FROM projects.machines WHERE machine_uuid = $1")
            .bind(machine)
            .fetch_one(persist.pool())
            .await?,
    )
}

async fn set_capability(
    persist: &PersistHandle,
    machine: Uuid,
    ok: bool,
    detail: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO projects.machine_capabilities (machine_uuid, capability, ok, detail)
         VALUES ($1, 'cli:claude', $2, $3)
         ON CONFLICT (machine_uuid, capability) DO UPDATE
            SET ok = EXCLUDED.ok, detail = EXCLUDED.detail, checked_at = now()",
    )
    .bind(machine)
    .bind(ok)
    .bind(detail)
    .execute(persist.pool())
    .await?;
    Ok(())
}

async fn boot(
    persist: &PersistHandle,
    machine: Uuid,
    started_secs_ago: f64,
    beaten_secs_ago: Option<f64>,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, started_at, heartbeat_at)
         VALUES ($1, $2, 'shared', now() - make_interval(secs => $3),
                 now() - make_interval(secs => $4))
         RETURNING id",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .bind(started_secs_ago)
    .bind(beaten_secs_ago)
    .fetch_one(persist.pool())
    .await?)
}

async fn beat_row(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<(i64, bool, bool)> {
    Ok(sqlx::query_as(
        "SELECT boot_id, beating, stale FROM state.machine_beat WHERE machine_uuid = $1",
    )
    .bind(machine)
    .fetch_one(persist.pool())
    .await?)
}

#[tokio::test]
async fn old_build_upsert_keeps_operator_name() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let machine = seed(&persist, "old-build-host").await?;
    persist.rename_machine(machine, "Operator Box").await?;
    sqlx::query(
        "INSERT INTO projects.machines(machine_uuid, name) VALUES ($1, $2)
         ON CONFLICT(machine_uuid) DO UPDATE SET name = EXCLUDED.name",
    )
    .bind(machine)
    .bind("old-build-host")
    .execute(persist.pool())
    .await?;
    assert_eq!(
        name_of(&persist, machine).await?,
        ("Operator Box".to_owned(), "operator".to_owned())
    );
    db.cleanup().await
}

#[tokio::test]
async fn second_operator_rename_takes() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let machine = seed(&persist, "twice-renamed-host").await?;
    persist.rename_machine(machine, "First").await?;
    persist.rename_machine(machine, "Second").await?;
    assert_eq!(
        name_of(&persist, machine).await?,
        ("Second".to_owned(), "operator".to_owned())
    );
    db.cleanup().await
}

#[tokio::test]
async fn capability_insert_raises_version() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let machine = seed(&persist, "insert-host").await?;
    let before = version_of(&persist, machine).await?;
    set_capability(&persist, machine, true, "/usr/bin/claude").await?;
    assert_eq!(version_of(&persist, machine).await?, before + 1);
    db.cleanup().await
}

#[tokio::test]
async fn capability_update_same_ok_keeps_version() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let machine = seed(&persist, "update-host").await?;
    set_capability(&persist, machine, true, "/usr/bin/claude").await?;
    let before = version_of(&persist, machine).await?;
    set_capability(&persist, machine, true, "/usr/local/bin/claude").await?;
    assert_eq!(version_of(&persist, machine).await?, before);
    set_capability(&persist, machine, false, "not on PATH").await?;
    assert_eq!(version_of(&persist, machine).await?, before + 1);
    set_capability(&persist, machine, false, "still not on PATH").await?;
    assert_eq!(version_of(&persist, machine).await?, before + 1);
    db.cleanup().await
}

#[tokio::test]
async fn machine_beat_reads_newest_boot() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let restarted = seed(&persist, "restarted-host").await?;
    boot(&persist, restarted, 600.0, Some(540.0)).await?;
    let newest = boot(&persist, restarted, 0.0, None).await?;
    assert_eq!(beat_row(&persist, restarted).await?, (newest, false, false));

    let stopped = seed(&persist, "stopped-host").await?;
    let stopped_boot = boot(&persist, stopped, 900.0, Some(240.0)).await?;
    assert_eq!(
        beat_row(&persist, stopped).await?,
        (stopped_boot, false, true)
    );

    let beating = seed(&persist, "beating-host").await?;
    let beating_boot = boot(&persist, beating, 300.0, Some(10.0)).await?;
    assert_eq!(
        beat_row(&persist, beating).await?,
        (beating_boot, true, false)
    );
    db.cleanup().await
}

#[tokio::test]
async fn backfill_matches_name_or_host_name() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let machine = seed(&persist, "fixer-host").await?;
    persist.rename_machine(machine, "Fixer").await?;
    let fixer: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO wright.followups (kind, title, body, fixer_machine)
         VALUES ('code_defect', 'migration test followup', 'body', 'fixer-host')
         RETURNING fixer_machine_uuid",
    )
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(fixer, Some(machine));

    let project: i64 = sqlx::query_scalar(
        "INSERT INTO projects.projects (project_path, display_name, first_seen, last_seen)
         VALUES ($1, 'machine-state-migrations', now(), now()) RETURNING id",
    )
    .bind(format!("/tmp/machine-state-migrations-{machine}"))
    .fetch_one(persist.pool())
    .await?;
    let filled: Option<String> = sqlx::query_scalar(
        "INSERT INTO memory.skill_installs
                (machine_uuid, project_id, folder, machine_name, skill_path,
                 lesson_watermark, first_written)
         VALUES ($1, $2, 'skill-folder', NULL, '/tmp/skill/SKILL.md', 0, current_date)
         RETURNING machine_name",
    )
    .bind(machine)
    .bind(project)
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(filled.as_deref(), Some("Fixer"));
    db.cleanup().await
}

#[tokio::test]
async fn dead_lease_rows_deleted() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let machine = seed(&persist, "lease-host").await?;
    sqlx::query(
        "INSERT INTO llm.worker_leases(role, machine_uuid, heartbeat_at)
         VALUES ('compressor_loop', $1, now()), ('wright_repair', $1, now()),
                ('memory_review', $1, now())",
    )
    .bind(machine)
    .execute(persist.pool())
    .await?;
    let statements: Vec<&str> = DEAD_LEASES_MIGRATION
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("--"))
        .collect();
    assert_eq!(statements, vec![DEAD_LEASES_DELETE]);
    sqlx::query("DELETE FROM llm.worker_leases WHERE role IN ('compressor_loop', 'wright_repair')")
        .execute(persist.pool())
        .await?;
    let left: Vec<String> = sqlx::query_scalar(
        "SELECT role FROM llm.worker_leases WHERE machine_uuid = $1 ORDER BY role",
    )
    .bind(machine)
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(left, vec!["memory_review".to_owned()]);
    db.cleanup().await
}
