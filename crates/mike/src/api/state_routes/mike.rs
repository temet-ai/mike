use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::api::handlers::health::state_section::{self, StateSection};
use crate::mike_state::work::WorkState;
use crate::mike_state::{Alerts, Fact, MikeState, SettingsInForce};
use crate::state::AppState;
use crate::store::persistence::state::actor_work::ActorWork;
use crate::store::persistence::state::mike_now::{MikeNowRow, WorkerRoleRow};
use crate::store::persistence::state::repeated_failures::RepeatedFailure;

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
    pub failing_read_at: Option<DateTime<Utc>>,
    pub failing: Option<Vec<RepeatedFailure>>,
    pub work_known: bool,
    pub work_read_at: Option<DateTime<Utc>>,
    pub work: Option<Vec<ActorWork>>,
    pub state: StateSection,
}

pub(crate) async fn get_mike_state(State(state): State<AppState>) -> Json<MikeStateAnswer> {
    let gathered = crate::api::handlers::health::gather(&state).await;
    let mike = crate::mike_state::cache().current();
    Json(answer(
        &state.in_force.load(),
        &mike,
        &crate::mike_state::work::current(),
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
    work: &WorkState,
    alerts: Alerts,
    now: DateTime<Utc>,
) -> MikeStateAnswer {
    let section = state_section::build(settings, mike, &alerts, now);
    let roles = mike.roles_at(now).known();
    let actors = work.known_at(now);
    MikeStateAnswer {
        status: alerts.status,
        alerts: alerts.alerts,
        notices: alerts.notices,
        read_at: mike.read_at,
        machines: machines_at(mike, roles.is_some()),
        roles_known: roles.is_some(),
        roles_read_at: mike.read_at,
        roles: roles.map(<[WorkerRoleRow]>::to_vec),
        failing_read_at: mike.failing.read_at,
        failing: mike.failing.known_at(now).map(<[RepeatedFailure]>::to_vec),
        work_known: actors.is_some(),
        work_read_at: work.read_at,
        work: actors.map(<[ActorWork]>::to_vec),
        state: section,
    }
}

#[cfg(test)]
#[path = "mike_tests.rs"]
mod tests;
