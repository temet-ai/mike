use std::future::Future;

use anyhow::Context;

use crate::state::AppState;
use crate::store::persistence::PersistHandle;

pub(super) async fn join_then<J, JF, R, RF>(
    persist: Option<&PersistHandle>,
    join: J,
    rest: R,
) -> anyhow::Result<()>
where
    J: FnOnce(PersistHandle) -> JF,
    JF: Future<Output = anyhow::Result<()>>,
    R: FnOnce() -> RF,
    RF: Future<Output = anyhow::Result<()>>,
{
    if let Some(persist) = persist {
        join(persist.clone())
            .await
            .context("mike could not join this machine to the database, so it will not start")?;
    }
    rest().await
}

pub(super) async fn join_host(persist: PersistHandle) -> anyhow::Result<()> {
    let identity = crate::machine_identity::load_default()
        .await
        .context("could not read or create this machine's identity file")?;
    let roles = crate::worker_roles::names();
    crate::machine_state::join(&persist, identity.machine_uuid, &roles)
        .await
        .with_context(|| format!("joining machine {} failed", identity.machine_uuid))?;
    Ok(())
}

pub(super) async fn start_heartbeat(state: &AppState, boot_id: Option<i64>) {
    if state.config().smoke_run {
        return;
    }
    let (Some(persist), Some(boot_id)) = (state.persist(), boot_id) else {
        return;
    };
    crate::machine_state::first_beat(persist, boot_id).await;
    crate::machine_state::spawn_heartbeat(persist.clone(), boot_id, state.shutdown());
}

#[cfg(test)]
#[path = "machine_join_tests.rs"]
mod machine_join_tests;
