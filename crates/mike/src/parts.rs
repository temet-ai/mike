pub use mike_base::parts::*;

use axum::Router;

use crate::state::AppState;
use crate::web_base::route_manifest::RouteEntry;
use crate::worker_state::WorkerSpec;

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;

pub(crate) fn all() -> Vec<Part<AppState>> {
    vec![crate::rerank_nightly::part()]
}

pub(crate) fn start_jobs(state: &AppState) {
    for job in all().iter().flat_map(|part| &part.jobs) {
        (job.start)(state);
    }
}

pub(crate) fn job_records() -> impl Iterator<Item = WorkerSpec> {
    all()
        .into_iter()
        .flat_map(|part| part.jobs)
        .flat_map(|job| job.records.iter().copied())
}

pub(crate) fn route_entries() -> impl Iterator<Item = RouteEntry> {
    routes().map(|route| route.entry)
}

pub(crate) fn mount(router: Router<AppState>, waited: bool) -> Router<AppState> {
    routes()
        .filter(|route| route.waited == waited)
        .fold(router, |router, route| {
            router.route(route.entry.path, route.handler)
        })
}

fn routes() -> impl Iterator<Item = Route<AppState>> {
    all().into_iter().flat_map(|part| part.routes)
}
