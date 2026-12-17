use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::api::handlers::health::state_section::{self, StateSection};
use crate::mike_state::{Alerts, Fact, MikeState, SettingsInForce};
use crate::state::AppState;
use crate::store::persistence::state::mike_now::{MikeNowRow, WorkerRoleRow};

#[derive(Debug, Serialize)]
pub(crate) struct MikeStateAnswer {
    pub status: &'static str,
    pub alerts: Vec<Fact>,
    pub notices: Vec<Fact>,
    pub read_at: Option<DateTime<Utc>>,
    pub machines: Vec<MikeNowRow>,
    pub roles_known: bool,
    pub roles_read_at: Option<DateTime<Utc>>,
    pub roles: Option<Vec<WorkerRoleRow>>,
    pub state: StateSection,
}

pub(crate) async fn get_mike_state(State(state): State<AppState>) -> Json<MikeStateAnswer> {
    let gathered = crate::api::handlers::health::gather(&state).await;
    let mike = crate::mike_state::cache().current();
    Json(answer(
        &state.in_force.load(),
        &mike,
        gathered.alerts,
        Utc::now(),
    ))
}

fn machines_at(mike: &MikeState, roles_known: bool) -> Vec<MikeNowRow> {
    let mut machines = mike.machines.clone();
    if !roles_known {
        for machine in &mut machines {
            machine.role_counts = serde_json::Value::Null;
        }
    }
    machines
}

fn answer(
    settings: &SettingsInForce,
    mike: &MikeState,
    alerts: Alerts,
    now: DateTime<Utc>,
) -> MikeStateAnswer {
    let section = state_section::build(settings, mike, &alerts, now);
    let roles = mike.roles_at(now).known();
    MikeStateAnswer {
        status: alerts.status,
        alerts: alerts.alerts,
        notices: alerts.notices,
        read_at: mike.read_at,
        machines: machines_at(mike, roles.is_some()),
        roles_known: roles.is_some(),
        roles_read_at: mike.read_at,
        roles: roles.map(<[WorkerRoleRow]>::to_vec),
        state: section,
    }
}
