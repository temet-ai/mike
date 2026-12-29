use uuid::Uuid;

use super::*;
use crate::mike_state::alerts::FLAGGED_ROLE_STATUSES;

const ROLE: &str = "steerer";
const INTAKE: &str = "session_job:steering_intake";
const STEER: &str = "session_job:fleet_steerer";
const BOTH: &[&str] = &[INTAKE, STEER];
const OLD_LEASE_SECS: f64 = 550_000.0;

struct Host {
    machine: Uuid,
    earlier_boot: i64,
    boot: i64,
}

async fn host(persist: &PersistHandle) -> anyhow::Result<Host> {
    let machine = machine(persist).await?;
    let mut boots = [0; 2];
    for (slot, started) in boots.iter_mut().zip([7200.0, 600.0]) {
        *slot = boot(
            persist,
            &Boot {
                machine,
                started_secs_ago: started,
                beaten_secs_ago: Some(10.0),
                known_roles: Some(&[ROLE]),
                migration_version: None,
            },
        )
        .await?;
    }
    let [earlier_boot, boot] = boots;
    Ok(Host {
        machine,
        earlier_boot,
        boot,
    })
}

async fn expect(persist: &PersistHandle, boot: i64, workers: &[&str]) -> anyhow::Result<()> {
    let names: Vec<String> = workers.iter().map(|name| (*name).to_owned()).collect();
    sqlx::query("UPDATE state.boots SET expected_workers = $2 WHERE id = $1")
        .bind(boot)
        .bind(names)
        .execute(persist.pool())
        .await?;
    Ok(())
}

fn working(worker: &str, boot: i64) -> WorkerRow {
    record(worker, ROLE, boot)
}

fn skipping(worker: &str, boot: i64, skip: &str) -> WorkerRow {
    WorkerRow {
        last_skip: Some(skip.to_owned()),
        skip_detail: Some(format!("{worker} says {skip}")),
        ..working(worker, boot)
    }
}

fn stale(worker: &str, boot: i64) -> WorkerRow {
    WorkerRow {
        updated_at: Some(Utc::now() - TimeDelta::minutes(10)),
        ..working(worker, boot)
    }
}

async fn records_are(
    persist: &PersistHandle,
    host: &Host,
    rows: &[WorkerRow],
) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM state.workers WHERE machine_uuid = $1")
        .bind(host.machine)
        .execute(persist.pool())
        .await?;
    persist.upsert_worker_rows(host.machine, rows).await?;
    Ok(())
}

async fn steerer(persist: &PersistHandle) -> anyhow::Result<WorkerRoleRow> {
    let mut found: Vec<WorkerRoleRow> = persist
        .read_worker_roles()
        .await?
        .into_iter()
        .filter(|row| row.role == ROLE)
        .collect();
    anyhow::ensure!(found.len() == 1, "one row for the role, got {found:?}");
    found
        .pop()
        .ok_or_else(|| anyhow::anyhow!("no row for the role"))
}

async fn assert_reads(
    persist: &PersistHandle,
    case: &str,
    status: &str,
    worker: &str,
) -> anyhow::Result<WorkerRoleRow> {
    let role = steerer(persist).await?;
    assert_eq!(role.status, status, "{case}");
    assert_eq!(role.worker.as_deref(), Some(worker), "{case}");
    assert_eq!(role.holder_machine, None, "{case}");
    assert_eq!(role.heartbeat_at, None, "{case}");
    assert!(!role.lease_fresh, "{case}");
    assert_eq!(
        FLAGGED_ROLE_STATUSES.contains(&role.status.as_str()),
        ["stopped", "not_admitted"].contains(&status),
        "{case}"
    );
    Ok(role)
}

#[tokio::test]
async fn session_job_role_is_judged_by_its_workers_not_by_the_lease() -> anyhow::Result<()> {
    let (db, persist) = isolated().await?;
    let one = host(&persist).await?;
    let two = host(&persist).await?;
    expect(&persist, one.boot, BOTH).await?;
    expect(&persist, two.boot, BOTH).await?;
    let cases = [
        (
            "both report",
            vec![working(INTAKE, one.boot), working(STEER, one.boot)],
            "running",
            STEER,
        ),
        (
            "the steerer reported only before the restart",
            vec![working(INTAKE, one.boot), working(STEER, one.earlier_boot)],
            "stopped",
            STEER,
        ),
        (
            "the steerer has never reported",
            vec![working(INTAKE, one.boot)],
            "stopped",
            STEER,
        ),
        (
            "the steerer is refused everywhere",
            vec![
                working(INTAKE, one.boot),
                skipping(STEER, one.boot, "cannot_serve"),
            ],
            "not_admitted",
            STEER,
        ),
        (
            "both are switched off",
            vec![
                skipping(INTAKE, one.boot, "toggle_off"),
                skipping(STEER, one.boot, "toggle_off"),
            ],
            "off",
            STEER,
        ),
        ("nothing reports", Vec::new(), "stopped", STEER),
    ];
    for (case, rows, status, worker) in &cases {
        records_are(&persist, &one, rows).await?;
        assert_reads(&persist, &format!("{case}, no lease"), status, worker).await?;
    }
    lease(&persist, ROLE, one.machine, OLD_LEASE_SECS).await?;
    for (case, rows, status, worker) in &cases {
        records_are(&persist, &one, rows).await?;
        assert_reads(&persist, &format!("{case}, old lease"), status, worker).await?;
    }
    db.cleanup().await
}

#[tokio::test]
async fn session_job_role_takes_a_worker_from_any_machine_and_ignores_unexpected_ones()
-> anyhow::Result<()> {
    let (db, persist) = isolated().await?;
    let one = host(&persist).await?;
    let two = host(&persist).await?;
    expect(&persist, one.boot, BOTH).await?;
    expect(&persist, two.boot, BOTH).await?;
    lease(&persist, ROLE, one.machine, OLD_LEASE_SECS).await?;

    let half = [working(INTAKE, one.boot), stale(STEER, one.boot)];
    records_are(&persist, &one, &half).await?;
    records_are(&persist, &two, &[working(STEER, two.boot)]).await?;
    assert_reads(&persist, "alive on another machine", "running", STEER).await?;
    records_are(&persist, &two, &[stale(STEER, two.boot)]).await?;
    assert_reads(&persist, "stale on both machines", "stopped", STEER).await?;

    let refused = skipping(STEER, two.boot, "cannot_serve");
    records_are(&persist, &two, &[refused]).await?;
    let role = assert_reads(&persist, "stale here, refused there", "not_admitted", STEER).await?;
    assert_eq!(
        role.skip_detail.as_deref(),
        Some("session_job:fleet_steerer says cannot_serve")
    );

    expect(&persist, one.boot, &[INTAKE]).await?;
    expect(&persist, two.boot, &[INTAKE]).await?;
    assert_reads(&persist, "no boot expects the steerer", "running", INTAKE).await?;

    expect(&persist, one.boot, &[]).await?;
    expect(&persist, two.boot, &[]).await?;
    let by_lease = steerer(&persist).await?;
    assert_eq!(by_lease.holder_machine, Some(one.machine));
    assert_eq!(by_lease.status, "lease_expired");
    db.cleanup().await
}
