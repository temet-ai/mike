use crate::store::persistence::PersistHandle;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::project_knowledge::LocationInput;
use std::fs;
use std::path::Path;
use uuid::Uuid;

pub(super) fn write(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)?;
    Ok(())
}

pub(super) async fn register(
    handle: &PersistHandle,
    project: &str,
    machine: Uuid,
    root: &Path,
) -> anyhow::Result<Uuid> {
    let row = handle
        .knowledge()
        .register_project_location(&LocationInput {
            project: project.into(),
            machine_uuid: crate::store::persistence::test_support::seed_machine(
                handle.pool(),
                machine,
            )
            .await?,
            root_path: root.to_string_lossy().into_owned(),
        })
        .await?;
    Ok(serde_json::from_value(row["location_uuid"].clone())?)
}

pub(super) async fn live_documents(
    handle: &PersistHandle,
    source: &str,
) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT d.relative_path FROM memory.knowledge_documents d
           JOIN memory.knowledge_sources s ON s.source_uuid = d.source_uuid
          WHERE s.name = $1 AND d.deleted_at IS NULL ORDER BY d.relative_path COLLATE \"C\"",
    )
    .bind(source)
    .fetch_all(handle.pool())
    .await?)
}

pub(super) fn durable_tempdir() -> std::io::Result<tempfile::TempDir> {
    tempfile::tempdir_in("/var/tmp")
}

use super::execute::{Outcome, run};
use crate::scoped_work::Executor;
use crate::store::persistence::knowledge_work as work;

#[derive(Default)]
pub(super) struct ScanMemo(Option<i64>);

pub(super) async fn executor(db: &PersistHandle, machine: Uuid) -> anyhow::Result<Executor> {
    let boot_id = sqlx::query_scalar(
        "INSERT INTO state.boots(machine_uuid,boot_generation,db_tier)
        VALUES($1,gen_random_uuid(),'shared') RETURNING id",
    )
    .bind(machine)
    .fetch_one(db.pool())
    .await?;
    work::start(db, machine).await?;
    Ok(Executor { machine, boot_id })
}

pub(super) async fn scan_machine(
    db: &PersistHandle,
    machine: Uuid,
    home: &Path,
    memo: &mut ScanMemo,
) -> anyhow::Result<Outcome> {
    let ex = match memo.0 {
        Some(boot_id) => Executor { machine, boot_id },
        None => {
            let ex = match executor(db, machine).await {
                Ok(ex) => ex,
                Err(e)
                    if e.downcast_ref::<sqlx::Error>()
                        .and_then(sqlx::Error::as_database_error)
                        .is_some_and(|e| e.is_foreign_key_violation()) =>
                {
                    return Ok(Outcome {
                        failed: 1,
                        ..Outcome::default()
                    });
                }
                Err(e) => return Err(e),
            };
            memo.0 = Some(ex.boot_id);
            ex
        }
    };
    sqlx::query("UPDATE state.knowledge_work SET due_at=now() WHERE machine_uuid=$1")
        .bind(machine)
        .execute(db.pool())
        .await?;
    let mut all = Outcome::default();
    loop {
        let jobs = work::claim(db, ex, 16).await?;
        if jobs.is_empty() {
            return Ok(all);
        }
        for job in jobs {
            let out = run(db, home, &job).await?;
            all.updated += out.updated;
            all.scanned += out.scanned;
            all.failed += out.failed;
            all.bytes += out.bytes;
        }
    }
}
