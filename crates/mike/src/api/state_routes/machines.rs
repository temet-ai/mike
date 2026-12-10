use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;

use crate::machine_state::MachineNow;
use crate::state::AppState;

pub(crate) async fn get_machines(
    State(state): State<AppState>,
) -> Result<Json<Vec<MachineNow>>, StatusCode> {
    let persist = state.persist().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let machines = persist.machines_now().await.map_err(|error| {
        tracing::warn!(%error, "get_machines: machines_now failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(machines))
}

pub(crate) async fn get_machine(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<MachineNow>, StatusCode> {
    let persist = state.persist().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    persist
        .machine_by_name_or_uuid(&name)
        .await
        .map_err(|error| {
            tracing::warn!(%error, machine = %name, "get_machine: lookup failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}
