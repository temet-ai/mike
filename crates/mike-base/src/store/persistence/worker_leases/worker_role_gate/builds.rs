use chrono::{DateTime, Duration as TimeDelta, Utc};
use uuid::Uuid;

use super::{Rig, TICK, gate, uuid_of};
use crate::store::persistence::PersistHandle;
use crate::worker_roles;

const N: &str = "1111111111111111111111111111111111111111";
const N_PLUS_1: &str = "2222222222222222222222222222222222222222";

fn build_n() -> DateTime<Utc> {
    Utc::now() - TimeDelta::days(2)
}

fn build_n_plus_1() -> DateTime<Utc> {
    Utc::now() - TimeDelta::days(1)
}

pub(super) async fn boot_on(
    rig: &Rig,
    machine: &PersistHandle,
    committed_at: Option<DateTime<Utc>>,
    sha: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO state.boots
                (machine_uuid, boot_generation, db_tier, build_sha, build_committed_at,
                 started_at, heartbeat_at)
         VALUES ($1, $2, 'shared', $3, $4, clock_timestamp(), now())",
    )
    .bind(uuid_of(machine)?)
    .bind(Uuid::new_v4())
    .bind(sha)
    .bind(committed_at)
    .execute(rig.base.pool())
    .await?;
    gate::expire_yielding_list(machine);
    Ok(())
}

async fn behind_and_newest(
    rig: &Rig,
    machine: &PersistHandle,
) -> anyhow::Result<(bool, Option<String>)> {
    let row = rig
        .base
        .machine_now(uuid_of(machine)?)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no machine_now row"))?;
    Ok((row.behind, row.newest_build_sha))
}

fn look_again(machine: &PersistHandle) {
    gate::expire_yielding_list(machine);
    machine.llm_leases.forget_all();
}

#[tokio::test]
async fn older_build_holder_gives_role_to_newer_build() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::WORK_REGISTRY;
    let b = rig.machine("b").await?;
    boot_on(&rig, &b, Some(build_n()), N).await?;
    assert!(b.holds_worker_role(role, TICK).await);

    let a = rig.machine("a").await?;
    boot_on(&rig, &a, Some(build_n_plus_1()), N_PLUS_1).await?;
    gate::expire_yielding_list(&b);
    assert!(!b.holds_worker_role(role, TICK).await);
    assert_eq!(rig.holder(role.name).await?, None);
    assert_eq!(gate::behind(&b).await.as_deref(), Some(N_PLUS_1));
    assert_eq!(
        behind_and_newest(&rig, &b).await?,
        (true, Some(N_PLUS_1.to_owned()))
    );
    assert!(!behind_and_newest(&rig, &a).await?.0);

    assert!(a.holds_worker_role(role, TICK).await);
    assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&a)?));
    rig.cleanup().await
}

#[tokio::test]
async fn newer_build_takes_lease_from_holder_that_never_yields() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::WORK_REGISTRY;
    let b = rig.machine("b").await?;
    boot_on(&rig, &b, None, N).await?;
    assert!(b.holds_worker_role(role, TICK).await);

    let a = rig.machine("a").await?;
    boot_on(&rig, &a, Some(build_n_plus_1()), N_PLUS_1).await?;
    assert!(a.holds_worker_role(role, TICK).await);
    assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&a)?));
    rig.cleanup().await
}

#[tokio::test]
async fn older_build_boot_takes_no_role_from_newer() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::WORK_REGISTRY;
    let a = rig.machine("a").await?;
    boot_on(&rig, &a, Some(build_n_plus_1()), N_PLUS_1).await?;
    assert!(a.holds_worker_role(role, TICK).await);

    let c = rig.machine("c").await?;
    boot_on(&rig, &c, Some(build_n()), N).await?;
    assert!(!c.holds_worker_role(role, TICK).await);
    assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&a)?));

    sqlx::query("DELETE FROM llm.worker_leases WHERE role = $1")
        .bind(role.name)
        .execute(rig.base.pool())
        .await?;
    look_again(&c);
    assert!(!c.holds_worker_role(role, TICK).await);
    assert_eq!(rig.holder(role.name).await?, None);

    look_again(&a);
    assert!(a.holds_worker_role(role, TICK).await);
    assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&a)?));
    rig.cleanup().await
}

#[tokio::test]
async fn lagging_machine_holds_again_once_on_newest_build() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let held = &worker_roles::WORK_REGISTRY;
    let free = &worker_roles::SEARCH_EVENTS_USED;
    let a = rig.machine("a").await?;
    boot_on(&rig, &a, Some(build_n_plus_1()), N_PLUS_1).await?;
    assert!(a.holds_worker_role(held, TICK).await);
    let b = rig.machine("b").await?;
    boot_on(&rig, &b, Some(build_n()), N).await?;
    assert!(!b.holds_worker_role(free, TICK).await);
    assert_eq!(rig.holder(free.name).await?, None);

    boot_on(&rig, &b, Some(build_n_plus_1()), N_PLUS_1).await?;
    look_again(&b);
    assert!(b.holds_worker_role(free, TICK).await);
    assert_eq!(rig.holder(free.name).await?, Some(uuid_of(&b)?));
    assert_eq!(gate::behind(&b).await, None);
    assert!(!behind_and_newest(&rig, &b).await?.0);
    rig.cleanup().await
}

#[tokio::test]
async fn unranked_build_is_behind_while_ranked_build_is_live() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let role = &worker_roles::WORK_REGISTRY;
    let unranked = rig.machine("unranked").await?;
    boot_on(&rig, &unranked, None, "dev-build").await?;
    assert!(unranked.holds_worker_role(role, TICK).await);
    assert!(!behind_and_newest(&rig, &unranked).await?.0);

    let ranked = rig.machine("ranked").await?;
    boot_on(&rig, &ranked, Some(build_n()), N).await?;
    look_again(&unranked);
    assert!(!unranked.holds_worker_role(role, TICK).await);
    assert_eq!(rig.holder(role.name).await?, None);
    assert_eq!(
        behind_and_newest(&rig, &unranked).await?,
        (true, Some(N.to_owned()))
    );
    assert!(ranked.holds_worker_role(role, TICK).await);
    assert_eq!(rig.holder(role.name).await?, Some(uuid_of(&ranked)?));
    rig.cleanup().await
}
