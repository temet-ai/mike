use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::jobs::AUDIT;
use super::runner::RunResult;
use super::{Schedule, Trigger, Worker, spec};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_machine};

async fn connect() -> anyhow::Result<(PersistHandle, TestDbHandle, Uuid)> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(persist.pool(), Uuid::new_v4()).await?;
    persist.set_host_machine(machine);
    Ok((persist, db, machine))
}

fn checkout(body: &str) -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(AUDIT.script);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(dir)
}

async fn heartbeat(persist: &PersistHandle) -> anyhow::Result<DateTime<Utc>> {
    Ok(
        sqlx::query_scalar("SELECT heartbeat_at FROM llm.worker_leases WHERE role = $1")
            .bind(AUDIT.name)
            .fetch_one(persist.pool())
            .await?,
    )
}

#[tokio::test]
async fn running_job_renews_its_lease_and_keeps_its_record_alive() -> anyhow::Result<()> {
    let (persist, _db, machine) = connect().await?;
    sqlx::query(
        "INSERT INTO llm.worker_leases (role, machine_uuid, heartbeat_at)
         VALUES ($1, $2, now() - interval '100 seconds')",
    )
    .bind(AUDIT.name)
    .bind(machine)
    .execute(persist.pool())
    .await?;
    let aged = heartbeat(&persist).await?;
    let done = tempfile::tempdir()?;
    let seen = done.path().join("beat-seen");
    let dir = checkout(&format!(
        "until [ -f '{}' ]; do sleep 0.05; done",
        seen.display()
    ))?;
    let record = spec::open(Some(&persist), &AUDIT).await;
    assert_eq!(
        record.as_ref().and_then(|r| r.row().updated_at),
        None,
        "nothing has written the record yet"
    );
    let worker = Worker {
        job: &AUDIT,
        root: dir.path().to_path_buf(),
        persist: Some(persist.clone()),
        machine: Some(machine),
        record,
        shutdown: CancellationToken::new(),
        schedule: Schedule::default(),
        enabled: true,
    };

    let beat = async {
        loop {
            let renewed = heartbeat(&persist).await? > aged + TimeDelta::seconds(90);
            let stamped = worker.record.as_ref().and_then(|r| r.row().updated_at);
            if renewed && stamped.is_some() {
                return anyhow::Ok(std::fs::write(&seen, "")?);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let run = worker.run_alive(Trigger::Schedule, Duration::from_millis(200));
    let (report, beaten) =
        tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(run, beat) })
            .await
            .map_err(|_| {
                anyhow::anyhow!("no beat reached the lease and the record during the run")
            })?;
    beaten?;
    let report = report.ok_or_else(|| anyhow::anyhow!("the run was not cancelled"))?;
    assert_eq!(report.result, RunResult::Succeeded);
    Ok(())
}
