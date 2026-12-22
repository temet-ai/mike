use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, Utc};
use serde_json::json;

pub(crate) mod assemble;
pub(crate) mod stages;
#[cfg(test)]
mod tests;

use assemble::{LearningLoop, StageInput, assemble};
use stages::{STAGES, StageDef, Switch};

use crate::api::handlers::{LoopJob, loop_job};
use crate::feature_toggles::get_toggle_enabled;
use crate::parts::PartSettings as _;
use crate::rerank_nightly::NightSettings;
use crate::rerank_nightly::part::TUNING_KEY;
use crate::state::AppState;
use crate::store::persistence::learning_loop::LoopCounts;
use crate::store::persistence::state::workers::WorkerRow;
use crate::store::persistence::web_repo::WebPersist as _;

const WINDOW_HOURS: i64 = 24;

fn refuse(status: StatusCode, message: String) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

pub(crate) async fn get_learning_loop(State(state): State<AppState>) -> Response {
    let Some(persist) = state.persist() else {
        return refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "persistence is disabled, so no stage of the learning loop can run".to_owned(),
        );
    };
    let now = Utc::now();
    let since = now - Duration::hours(WINDOW_HOURS);
    let seen = Seen::gather(persist, now).await;
    match persist.web().learning_loop_counts(since).await {
        Ok(counts) => Json(build(&state, &counts, &seen, since)).into_response(),
        Err(error) => refuse(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("could not count what the learning loop wrote since {since}: {error}"),
        ),
    }
}

pub(crate) fn build(
    state: &AppState,
    counts: &LoopCounts,
    seen: &Seen,
    since: DateTime<Utc>,
) -> LearningLoop {
    let inputs = STAGES
        .iter()
        .map(|def| stage_input(state, def, counts, seen))
        .collect();
    assemble(since, inputs)
}

fn stage_input(
    state: &AppState,
    def: &'static StageDef,
    counts: &LoopCounts,
    seen: &Seen,
) -> StageInput {
    let rows = def.rows.map(|rows| rows(counts));
    let mut input = StageInput {
        def,
        toggle_key: None,
        enabled: true,
        last_ran_at: rows.and_then(|(_, at)| at),
        running_since: None,
        last_outcome: None,
        produced_24h: rows.map(|(produced, _)| produced),
        failing: false,
    };
    match def.switch {
        Switch::Always => {}
        Switch::Toggle(key) => {
            input.toggle_key = Some(key);
            let toggles = state.in_force.toggles();
            input.enabled = get_toggle_enabled(&toggles, key).unwrap_or(false);
        }
        Switch::RerankTuning => {
            input.toggle_key = Some(TUNING_KEY);
            input.enabled = NightSettings::in_force(&state.in_force).tuning_enabled;
        }
        Switch::Job(name) => apply_job(&mut input, name, seen),
    }
    if let Some(worker) = def.worker {
        apply_worker(&mut input, worker, &seen.workers);
    }
    input
}

fn apply_worker(input: &mut StageInput, worker: &str, workers: &[WorkerRow]) {
    let rows = workers.iter().filter(|row| row.worker == worker);
    let finished = rows.clone().filter_map(|row| row.last_finished_at).max();
    input.last_ran_at = finished.max(input.last_ran_at);
    let Some(newest) = rows.max_by_key(|row| row.updated_at) else {
        return;
    };
    input.running_since = (newest.last_outcome.as_deref() == Some("started"))
        .then_some(newest.last_started_at)
        .flatten();
    input.last_outcome = Some(json!({
        "outcome": newest.last_outcome,
        "skip": newest.last_skip,
        "off": newest.last_skip.as_deref().is_some_and(|skip| skip == "toggle_off" || skip == "disabled_setting"),
    }));
}

fn apply_job(input: &mut StageInput, name: &str, seen: &Seen) {
    let Some(job) = seen.jobs.iter().find(|job| job.view.id == name) else {
        return;
    };
    let view = &job.view;
    input.toggle_key = Some(job.enabled_key);
    input.enabled = view.enabled;
    input.last_ran_at = view.last_finished_at.max(input.last_ran_at);
    input.running_since = view.running_since;
    input.failing = job.failing;
    input.last_outcome = Some(json!({
        "state": view.state,
        "exit_code": view.last_exit_code,
        "detail": view.detail,
    }));
}

pub(crate) struct Seen {
    pub(crate) workers: Vec<WorkerRow>,
    pub(crate) jobs: Vec<LoopJob>,
}

impl Seen {
    pub(crate) async fn gather(
        persist: &crate::store::persistence::PersistHandle,
        now: DateTime<Utc>,
    ) -> Self {
        let workers = persist
            .load_worker_rows_all()
            .await
            .map(|rows| rows.into_iter().map(|(_, row)| row).collect())
            .unwrap_or_default();
        let mut jobs = Vec::new();
        for job in crate::scheduled_jobs::JOBS.iter() {
            if let Some(found) = loop_job(Some(persist), job.name, now).await {
                jobs.push(found);
            }
        }
        Self { workers, jobs }
    }
}
