use super::{ROLE, Rig, TICK, agy_role, can, gate, uuid_of};
use crate::machine_state::Capability;
use crate::store::persistence::PersistHandle;
use crate::worker_roles::{self, RoleSpec};
use crate::worker_state::{Cadence, Skip, WorkerSpec, record};

const WORKER: WorkerSpec = WorkerSpec::new("test_refused_worker", Cadence::Every(TICK));

async fn stored(
    persist: &PersistHandle,
    role: &'static RoleSpec,
) -> anyhow::Result<(Option<String>, Option<String>)> {
    let record = record(Some(persist), WORKER).await;
    let Err(refusal) = persist.worker_role_admission(role, TICK).await else {
        anyhow::bail!("{} was admitted", role.name);
    };
    record.refused(refusal);
    let machine = uuid_of(persist)?;
    persist
        .upsert_worker_rows(machine, &[record.row()])
        .await?;
    let row = persist
        .load_worker_row(machine, WORKER.name)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no worker row"))?;
    Ok((row.last_skip, row.skip_detail))
}

#[tokio::test]
async fn refused_worker_records_the_real_reason() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let embedder = &worker_roles::KNOWLEDGE_EMBEDDING;
    let failing = rig.machine("failing-embedder").await?;
    can(&failing, &[(Capability::EmbedderEndpoint, false)]).await?;
    let (skip, detail) = stored(&failing, embedder).await?;
    assert_eq!(skip.as_deref(), Some(Skip::CannotServe.as_str()));
    let crate::machine_state::Verdict::No(said) = gate::may_hold(&failing, embedder).await else {
        anyhow::bail!("the check did not refuse");
    };
    assert_eq!(detail, Some(said));

    agy_role(&rig).await?;
    let holder = rig.machine("holder").await?;
    let waiting = rig.machine("waiting").await?;
    for machine in [&holder, &waiting] {
        can(machine, &[(Capability::AgyCli, true)]).await?;
    }
    assert!(holder.holds_worker_role(ROLE, TICK).await);
    assert_eq!(
        stored(&waiting, ROLE).await?,
        (Some(Skip::LeaseHeldElsewhere.as_str().to_owned()), None)
    );

    let older = rig.machine("older").await?;
    let newer = rig.machine("newer").await?;
    for (machine, days) in [(&older, 2), (&newer, 1)] {
        super::builds::boot_on(
            &rig,
            machine,
            Some(chrono::Utc::now() - chrono::TimeDelta::days(days)),
            &days.to_string().repeat(40),
        )
        .await?;
    }
    gate::expire_yielding_list(&older);
    assert_eq!(
        stored(&older, &worker_roles::WORK_REGISTRY).await?,
        (Some(Skip::NewerBuild.as_str().to_owned()), None)
    );
    rig.cleanup().await
}
