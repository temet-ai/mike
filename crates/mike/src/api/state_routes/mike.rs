use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::api::handlers::health::state_section::{self, StateSection};
use crate::mike_state::Fact;
use crate::state::AppState;
use crate::store::persistence::state::mike_now::{MikeNowRow, WorkerRoleRow};

#[derive(Debug, Serialize)]
pub(crate) struct MikeStateAnswer {
    pub status: &'static str,
    pub alerts: Vec<Fact>,
    pub notices: Vec<Fact>,
    pub read_at: Option<DateTime<Utc>>,
    pub machines: Vec<MikeNowRow>,
    pub roles: Vec<WorkerRoleRow>,
    pub state: StateSection,
}

pub(crate) async fn get_mike_state(State(state): State<AppState>) -> Json<MikeStateAnswer> {
    let gathered = crate::api::handlers::health::gather(&state).await;
    let mike = crate::mike_state::cache().current();
    let section = state_section::build(&state.in_force.load(), &mike, &gathered.alerts);
    let alerts = gathered.alerts;
    Json(MikeStateAnswer {
        status: alerts.status,
        alerts: alerts.alerts,
        notices: alerts.notices,
        read_at: mike.read_at,
        machines: mike.machines.clone(),
        roles: mike.roles.clone(),
        state: section,
    })
}
