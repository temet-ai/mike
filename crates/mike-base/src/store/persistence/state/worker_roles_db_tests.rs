use std::collections::HashMap;

use chrono::{TimeDelta, Utc};
use uuid::Uuid;

use super::db_test_support::{Boot, boot, isolated, lease, machine};
use super::mike_now::WorkerRoleRow;
use super::workers::WorkerRow;
use crate::store::persistence::PersistHandle;

mod session_jobs;

const KNOWN: &[&str] = &[
    "r_running",
    "r_quiet",
    "r_off",
    "r_stopped",
    "r_down",
    "r_predates",
    "r_nobody",
    "r_nolease_off",
    "rerank_nightly",
    "r_weekly_running",
    "r_weekly_stale",
    "r_quiet_nobody",
];

const WEEKLY_JOB: crate::worker_state::WorkerSpec = crate::worker_state::WorkerSpec::new(
    "scheduled_job:test_weekly",
    crate::worker_state::Cadence::Every(std::time::Duration::from_secs(7 * 86_400)),
)
.ticks_every(std::time::Duration::from_secs(60))
.role(&crate::worker_roles::JUDGE_WORKER);

fn weekly_record(worker: &str, role: &str, boot_id: i64, written_secs_ago: i64) -> WorkerRow {
    WorkerRow {
        worker: worker.to_owned(),
        role: Some(role.to_owned()),
        boot_id: Some(boot_id),
        updated_at: Some(Utc::now() - TimeDelta::seconds(written_secs_ago)),
        ..crate::worker_state::record::blank_row(&WEEKLY_JOB)
    }
}

fn record(worker: &str, role: &str, boot_id: i64) -> WorkerRow {
    WorkerRow {
        worker: worker.to_owned(),
        role: Some(role.to_owned()),
        boot_id: Some(boot_id),
        cadence_kind: "every".to_owned(),
        cadence_secs: Some(60),
        record_interval_secs: 60,
        ..WorkerRow::default()
    }
}

async fn roles(persist: &PersistHandle) -> anyhow::Result<HashMap<String, WorkerRoleRow>> {
    Ok(persist
        .read_worker_roles()
        .await?
        .into_iter()
        .map(|row| (row.role.clone(), row))
        .collect())
}

fn status<'a>(roles: &'a HashMap<String, WorkerRoleRow>, role: &str) -> Option<&'a str> {
    roles.get(role).map(|row| row.status.as_str())
}

struct Machines {
    up: Uuid,
    down: Uuid,
    old: Uuid,
    up_boot: i64,
    up_previous_boot: i64,
}

async fn seed_machines(persist: &PersistHandle) -> anyhow::Result<Machines> {
    let up = machine(persist).await?;
    let down = machine(persist).await?;
    let old = machine(persist).await?;
    let up_previous_boot = boot(
        persist,
        &Boot {
            machine: up,
            started_secs_ago: 7200.0,
            beaten_secs_ago: Some(3600.0),
            known_roles: Some(KNOWN),
            migration_version: None,
        },
    )
    .await?;
    let up_boot = boot(
        persist,
        &Boot {
            machine: up,
            started_secs_ago: 600.0,
            beaten_secs_ago: Some(10.0),
            known_roles: Some(KNOWN),
            migration_version: None,
        },
    )
    .await?;
    boot(
        persist,
        &Boot {
            machine: down,
            started_secs_ago: 3600.0,
            beaten_secs_ago: Some(900.0),
            known_roles: Some(KNOWN),
            migration_version: None,
        },
    )
    .await?;
    boot(
        persist,
        &Boot {
            machine: old,
            started_secs_ago: 600.0,
            beaten_secs_ago: Some(10.0),
            known_roles: None,
            migration_version: None,
        },
    )
    .await?;
    Ok(Machines {
        up,
        down,
        old,
        up_boot,
        up_previous_boot,
    })
}

async fn seed_roles(persist: &PersistHandle, m: &Machines) -> anyhow::Result<()> {
    for role in ["r_running", "r_quiet", "r_off", "r_stopped"] {
        lease(persist, role, m.up, 5.0).await?;
    }
    lease(persist, "r_down", m.down, 5.0).await?;
    lease(persist, "r_predates", m.old, 5.0).await?;
    lease(persist, "r_retired", m.old, 5.0).await?;
    lease(persist, "rerank_nightly", m.up, 29.0 * 60.0).await?;
    let quiet = WorkerRow {
        quiet_until: Some(Utc::now() + TimeDelta::hours(1)),
        last_skip: Some("quiet_window".to_owned()),
        ..record("w_quiet", "r_quiet", m.up_boot)
    };
    let off = WorkerRow {
        last_skip: Some("toggle_off".to_owned()),
        ..record("w_off", "r_off", m.up_boot)
    };
    let nolease_off = WorkerRow {
        last_skip: Some("disabled_setting".to_owned()),
        ..record("w_nolease_off", "r_nolease_off", m.up_boot)
    };
    let rerank = WorkerRow {
        cadence_kind: "window".to_owned(),
        record_interval_secs: 600,
        lease_timeout_secs: Some(1800),
        ..record("rerank_nightly", "rerank_nightly", m.up_boot)
    };
    persist
        .upsert_worker_rows(
            m.up,
            &[
                record("w_running", "r_running", m.up_boot),
                quiet,
                off,
                record("w_stopped", "r_stopped", m.up_previous_boot),
                nolease_off,
                rerank,
            ],
        )
        .await?;
    Ok(())
}

#[tokio::test]
async fn worker_roles_view_tells_quiet_from_stopped() -> anyhow::Result<()> {
    let (db, persist) = isolated().await?;
    let m = seed_machines(&persist).await?;
    seed_roles(&persist, &m).await?;

    let seen = roles(&persist).await?;
    assert_eq!(status(&seen, "r_running"), Some("running"));
    assert_eq!(status(&seen, "r_quiet"), Some("quiet_on_schedule"));
    assert_eq!(status(&seen, "r_off"), Some("off"));
    assert_eq!(status(&seen, "r_stopped"), Some("stopped"));
    assert_eq!(status(&seen, "r_down"), Some("holder_down"));
    assert_eq!(status(&seen, "r_predates"), Some("build_predates_state"));
    assert_eq!(status(&seen, "r_retired"), Some("retired"));
    assert_eq!(status(&seen, "r_nobody"), Some("held_by_nobody"));
    assert_eq!(status(&seen, "r_nolease_off"), Some("off"));
    for role in ["r_quiet", "r_off", "r_down"] {
        assert_eq!(seen.get(role).map(|r| r.lease_fresh), Some(true), "{role}");
    }
    assert_eq!(seen.get("r_nobody").map(|r| r.holder_machine), Some(None));

    let rerank = seen.get("rerank_nightly");
    assert_eq!(rerank.map(|r| r.status.as_str()), Some("running"));
    assert_eq!(rerank.map(|r| r.lease_fresh), Some(true));

    lease(&persist, "rerank_nightly", m.up, 31.0 * 60.0).await?;
    let later = roles(&persist).await?;
    assert_eq!(status(&later, "rerank_nightly"), Some("lease_expired"));
    assert_eq!(
        later.get("rerank_nightly").map(|r| r.lease_fresh),
        Some(false)
    );

    let quiet_rerank = WorkerRow {
        quiet_until: Some(Utc::now() + TimeDelta::hours(1)),
        ..record("rerank_nightly", "rerank_nightly", m.up_boot)
    };
    let quiet_nobody = WorkerRow {
        quiet_until: Some(Utc::now() + TimeDelta::hours(1)),
        ..record("w_quiet_nobody", "r_quiet_nobody", m.up_boot)
    };
    persist
        .upsert_worker_rows(m.up, &[quiet_rerank, quiet_nobody])
        .await?;
    let night = roles(&persist).await?;
    for role in ["rerank_nightly", "r_quiet_nobody"] {
        assert_eq!(status(&night, role), Some("quiet_on_schedule"), "{role}");
        assert_eq!(night.get(role).map(|r| r.lease_fresh), Some(false));
    }

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn weekly_job_role_reads_stopped_two_minutes_after_its_record_stops() -> anyhow::Result<()> {
    let (db, persist) = isolated().await?;
    let m = seed_machines(&persist).await?;
    lease(&persist, "r_weekly_running", m.up, 5.0).await?;
    lease(&persist, "r_weekly_stale", m.up, 5.0).await?;
    persist
        .upsert_worker_rows(
            m.up,
            &[
                weekly_record("w_weekly_running", "r_weekly_running", m.up_boot, 50),
                weekly_record("w_weekly_stale", "r_weekly_stale", m.up_boot, 130),
            ],
        )
        .await?;

    let seen = roles(&persist).await?;
    assert_eq!(status(&seen, "r_weekly_running"), Some("running"));
    assert_eq!(status(&seen, "r_weekly_stale"), Some("stopped"));
    assert_eq!(
        seen.get("r_weekly_running").map(|r| r.lease_fresh),
        Some(true)
    );

    lease(&persist, "r_weekly_running", m.up, 200.0).await?;
    let later = roles(&persist).await?;
    assert_eq!(
        later.get("r_weekly_running").map(|r| r.lease_fresh),
        Some(false),
        "the lease times out after the 60 s tick's timeout, not the week's"
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn alive_loop_does_not_imply_admitted_work_or_current_lease() -> anyhow::Result<()> {
    let (db, persist) = isolated().await?;
    let m = seed_machines(&persist).await?;
    seed_roles(&persist, &m).await?;
    for (skip, expected) in [
        ("usage_limited", "quota_wait"),
        ("lease_held_elsewhere", "not_admitted"),
    ] {
        let row = WorkerRow {
            last_skip: Some(skip.to_owned()),
            ..record("w_running", "r_running", m.up_boot)
        };
        persist.upsert_worker_rows(m.up, &[row]).await?;
        assert_eq!(status(&roles(&persist).await?, "r_running"), Some(expected));
    }
    lease(&persist, "r_running", m.up, 3600.0).await?;
    assert_eq!(
        status(&roles(&persist).await?, "r_running"),
        Some("lease_expired")
    );
    lease(&persist, "r_off", m.up, 3600.0).await?;
    assert_eq!(status(&roles(&persist).await?, "r_off"), Some("off"));
    db.cleanup().await
}

#[tokio::test]
async fn unleased_role_retains_quota_and_capability_refusals() -> anyhow::Result<()> {
    let (db, persist) = isolated().await?;
    let m = seed_machines(&persist).await?;
    let disabled = WorkerRow {
        last_skip: Some("toggle_off".to_owned()),
        ..record("w_disabled", "r_nobody", m.up_boot)
    };
    persist.upsert_worker_rows(m.up, &[disabled]).await?;
    for (skip, expected) in [
        (Some("usage_limited"), "quota_wait"),
        (Some("cannot_serve"), "not_admitted"),
        (None, "held_by_nobody"),
    ] {
        let available = WorkerRow {
            last_skip: skip.map(str::to_owned),
            ..record("w_available", "r_nobody", m.up_boot)
        };
        persist.upsert_worker_rows(m.up, &[available]).await?;
        let seen = roles(&persist).await?;
        let row = seen
            .get("r_nobody")
            .ok_or_else(|| anyhow::anyhow!("missing role"))?;
        assert_eq!(row.status, expected);
        assert_eq!(row.holder_machine, None);
        assert_eq!(row.worker.as_deref(), Some("w_available"));
        assert_eq!(row.last_skip.as_deref(), skip);
    }
    db.cleanup().await
}

#[tokio::test]
async fn unheld_role_gives_the_reason_of_the_machine_that_could_not_take_it() -> anyhow::Result<()>
{
    let (db, persist) = isolated().await?;
    let m = seed_machines(&persist).await?;
    let second = machine(&persist).await?;
    let second_boot = boot(
        &persist,
        &Boot {
            machine: second,
            started_secs_ago: 600.0,
            beaten_secs_ago: Some(10.0),
            known_roles: Some(KNOWN),
            migration_version: None,
        },
    )
    .await?;
    let refused = WorkerRow {
        last_skip: Some("cannot_serve".to_owned()),
        skip_detail: Some("the embedder: connection refused".to_owned()),
        updated_at: Some(Utc::now() - TimeDelta::seconds(20)),
        ..record("w_embed", "r_nobody", m.up_boot)
    };
    let waited = WorkerRow {
        last_skip: Some("lease_held_elsewhere".to_owned()),
        updated_at: Some(Utc::now()),
        ..record("w_embed", "r_nobody", second_boot)
    };
    persist.upsert_worker_rows(m.up, &[refused]).await?;
    persist.upsert_worker_rows(second, &[waited]).await?;
    let seen = roles(&persist).await?;
    let row = seen
        .get("r_nobody")
        .ok_or_else(|| anyhow::anyhow!("missing role"))?;
    assert_eq!(row.status, "not_admitted");
    assert_eq!(row.last_skip.as_deref(), Some("cannot_serve"));
    assert_eq!(
        row.status_in_words(),
        "not admitted (the embedder: connection refused)"
    );
    assert!(!crate::worker_roles::names().contains(&"eval"));
    db.cleanup().await
}
