use std::sync::Arc;
use std::time::Duration;

use uuid::Uuid;

use super::AppState;
use crate::feature_toggles::ResolvedToggles;
use crate::feature_toggles::freeze::{freeze_row, load_into, resolved_of_row};
use crate::mike_state::SettingsInForce;
use crate::store::persistence::PersistHandle;

pub const SWEEP_BATCH: i64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrozenBasis {
    Process,
    Stored,
}

#[derive(Debug, Clone)]
pub struct Frozen {
    pub toggles: Arc<ResolvedToggles>,
    pub machine: Option<Uuid>,
    pub basis: FrozenBasis,
}

pub fn record_first_freeze(state: &AppState, session_id: &str, in_force: &SettingsInForce) {
    let Some(persist) = state.persist().cloned() else {
        return;
    };
    let (Some(machine), Ok(session)) = (persist.host_machine(), Uuid::parse_str(session_id)) else {
        return;
    };
    let Some(row) = freeze_row(session, machine, in_force) else {
        return;
    };
    if tokio::runtime::Handle::try_current().is_err() {
        return;
    }
    tokio::spawn(async move {
        match persist.insert_toggle_freeze(&row).await {
            Ok(true) => {}
            Ok(false) => log_kept_stored(&persist, session, row.version).await,
            Err(error) => {
                tracing::warn!(error = %error, session_id = %session, "toggle freeze not saved; a restart freezes this session again");
            }
        }
    });
}

async fn log_kept_stored(persist: &PersistHandle, session: Uuid, ours: Option<i64>) {
    let stored = persist
        .load_toggle_freeze(session)
        .await
        .ok()
        .flatten()
        .and_then(|row| row.version);
    tracing::info!(
        event = "toggle_freeze_kept_stored",
        session_id = %session,
        stored_version = ?stored,
        this_process_version = ?ours,
        "a stored freeze from another machine or an earlier boot stands for this session's delivery record"
    );
}

pub async fn boot_load(state: &AppState, deadline: Duration) -> Option<usize> {
    let persist = state.persist()?;
    let machine = persist.host_machine()?;
    let cache = &state.session_toggle_cache;
    match tokio::time::timeout(deadline, load_into(persist, machine, cache)).await {
        Ok(Ok(loaded)) => Some(loaded),
        Ok(Err(error)) => unloaded(&error.to_string()),
        Err(_) => unloaded("timed out"),
    }
}

fn unloaded(reason: &str) -> Option<usize> {
    tracing::warn!(
        event = "toggle_freeze_unloaded",
        reason,
        "session toggle freezes not loaded at boot; sessions seen before the restart freeze again"
    );
    None
}

pub async fn frozen_for_delivery(state: &AppState, session: &str) -> Option<Frozen> {
    if let Some(held) = state.session_toggle_cache.get(session) {
        return Some(Frozen {
            toggles: held.clone(),
            machine: state.persist().and_then(PersistHandle::host_machine),
            basis: FrozenBasis::Process,
        });
    }
    let persist = state.persist()?;
    let row = persist
        .load_toggle_freeze(Uuid::parse_str(session).ok()?)
        .await
        .ok()
        .flatten()?;
    Some(Frozen {
        toggles: Arc::new(resolved_of_row(&row)?),
        machine: Some(row.machine_uuid),
        basis: FrozenBasis::Stored,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FreezeReport {
    pub frozen_version: Option<i64>,
    pub frozen_machine: Option<Uuid>,
    pub in_force_version: Option<i64>,
    pub basis: &'static str,
}

pub fn report(frozen: Option<&Frozen>, in_force_version: Option<i64>) -> FreezeReport {
    let frozen_version = frozen.and_then(|held| held.toggles.version);
    let basis = match (frozen, frozen_version) {
        (_, None) => "unknown",
        (Some(held), Some(_)) if held.basis == FrozenBasis::Stored => "stored",
        _ => "process",
    };
    FreezeReport {
        frozen_version,
        frozen_machine: frozen.and_then(|held| held.machine),
        in_force_version,
        basis,
    }
}

#[cfg(test)]
#[path = "toggle_freeze_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "toggle_freeze_db_tests.rs"]
mod db_tests;
