use std::time::Duration;

use uuid::Uuid;

use super::{Rig, TICK, age_lease, beat_now, can, gate, uuid_of};
use crate::machine_state::Capability;
use crate::worker_roles;

#[tokio::test]
async fn holder_on_down_machine_does_not_make_others_wait() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::RERANK_NIGHTLY;
    let long = Duration::from_secs(3600);
    let dead = rig.machine("dead").await?;
    let alive = rig.machine("alive").await?;
    can(&dead, &[(Capability::RerankerEndpoint, true)]).await?;
    can(&alive, &[(Capability::RerankerEndpoint, true)]).await?;
    beat_now(&rig.base, uuid_of(&dead)?, 5).await?;
    assert!(dead.holds_worker_role(role, long).await);
    assert!(!alive.holds_worker_role(role, long).await);

    sqlx::query(
        "UPDATE state.boots SET heartbeat_at = now() - interval '200 seconds' WHERE machine_uuid = $1",
    )
    .bind(uuid_of(&dead)?)
    .execute(rig.base.pool())
    .await?;
    age_lease(&rig, role.name, 200).await?;
    alive.llm_leases.pass_time(super::super::RECHECK_FLOOR);
    gate::expire_yielding_list(&alive);
    assert!(alive.holds_worker_role(role, long).await);
    assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&alive)?));
    rig.cleanup().await
}

#[tokio::test]
async fn holder_with_late_beat_under_180s_keeps_lease() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::RERANK_NIGHTLY;
    let long = Duration::from_secs(3600);
    let late = rig.machine("late").await?;
    can(&late, &[(Capability::RerankerEndpoint, true)]).await?;
    assert!(late.holds_worker_role(role, long).await);
    beat_now(&rig.base, uuid_of(&late)?, 150).await?;

    let other = rig.machine("other").await?;
    can(&other, &[(Capability::RerankerEndpoint, true)]).await?;
    assert!(!other.holds_worker_role(role, long).await);
    assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&late)?));
    rig.cleanup().await
}

#[tokio::test]
async fn holder_whose_beats_fail_for_120s_stops_holding() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::WORK_REGISTRY;
    let holder = rig.machine("holder").await?;
    holder.set_last_beat_age(Duration::from_secs(10));
    assert!(holder.holds_worker_role(role, TICK).await);
    age_lease(&rig, role.name, 30).await?;

    holder.set_last_beat_age(Duration::from_secs(125));
    assert!(!holder.holds_worker_role(role, TICK).await);
    let still: f64 = sqlx::query_scalar(
        "SELECT EXTRACT(EPOCH FROM now() - heartbeat_at)::float8 FROM llm.worker_leases WHERE role = $1",
    )
    .bind(role.name)
    .fetch_one(rig.base.pool())
    .await?;
    assert!(still >= 29.0, "the fenced holder renewed its lease");

    holder.set_last_beat_age(Duration::from_secs(5));
    assert!(holder.holds_worker_role(role, TICK).await);
    rig.cleanup().await
}

#[tokio::test]
async fn no_beat_yet_is_not_fenced_and_not_down() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::WORK_REGISTRY;
    let starting = rig.machine("starting").await?;
    assert_eq!(starting.last_beat_age(), None);
    assert!(starting.holds_worker_role(role, TICK).await);
    sqlx::query(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier) VALUES ($1, $2, 'shared')",
    )
    .bind(uuid_of(&starting)?)
    .bind(Uuid::new_v4())
    .execute(rig.base.pool())
    .await?;
    let starting = uuid_of(&starting)?;
    assert!(
        !rig.base
            .machines_yielding()
            .await?
            .iter()
            .any(|machine| machine.machine_uuid == starting)
    );
    rig.cleanup().await
}

#[tokio::test]
async fn down_list_is_read_at_most_once_per_30s() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let other = rig.machine("other").await?;
    for role in [
        &worker_roles::WORK_REGISTRY,
        &worker_roles::SEARCH_EVENTS_USED,
        &worker_roles::SEAT_MEMORY_INDEX,
    ] {
        assert!(other.holds_worker_role(role, TICK).await);
    }
    let me = rig.machine("me").await?;
    for _ in 0..7 {
        for role in [
            &worker_roles::WORK_REGISTRY,
            &worker_roles::SEARCH_EVENTS_USED,
            &worker_roles::SEAT_MEMORY_INDEX,
        ] {
            assert!(!me.holds_worker_role(role, Duration::ZERO).await);
        }
        me.llm_leases.forget_all();
    }
    assert_eq!(gate::yielding_list_reads(&me), 1);
    rig.cleanup().await
}

#[tokio::test]
async fn old_build_holder_keeps_lease_timeout() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::RERANK_NIGHTLY;
    let long = Duration::from_secs(3600);
    let old = Uuid::new_v4();
    sqlx::query("INSERT INTO projects.machines (machine_uuid, name) VALUES ($1, 'old-build')")
        .bind(old)
        .execute(rig.base.pool())
        .await?;
    sqlx::query(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, started_at)
         VALUES ($1, $2, 'shared', now() - interval '2 hours')",
    )
    .bind(old)
    .bind(Uuid::new_v4())
    .execute(rig.base.pool())
    .await?;
    sqlx::query(
        "INSERT INTO llm.worker_leases (role, machine_uuid, heartbeat_at)
         VALUES ($1, $2, now() - interval '20 minutes')",
    )
    .bind(role.name)
    .bind(old)
    .execute(rig.base.pool())
    .await?;

    let new = rig.machine("new-build").await?;
    can(&new, &[(Capability::RerankerEndpoint, true)]).await?;
    assert!(!new.holds_worker_role(role, long).await);
    assert_eq!(rig.holder(role.name).await?, Some(old));
    rig.cleanup().await
}
