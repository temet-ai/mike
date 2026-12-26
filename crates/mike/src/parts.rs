pub use mike_base::parts::*;

use crate::state::AppState;
use crate::worker_state::WorkerSpec;

#[cfg(test)]
mod tests;

pub(crate) fn all() -> Vec<Part<AppState>> {
    vec![
        crate::rerank_nightly::part(),
        crate::dossier::part::part(),
        crate::finish_checks::part(),
        crate::api::improvement::repeats::part(),
        crate::lesson_proposer::finish_checks::part::part(),
        crate::decision_labels::part(),
        crate::local_answers::part(),
        crate::prompt_assistant::part(),
        mike_launch::api::tether_tools::part(),
    ]
}

pub(crate) fn spawn_jobs(state: &AppState) {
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

pub(crate) fn routes() -> impl Iterator<Item = Route<AppState>> {
    all().into_iter().flat_map(|part| part.routes)
}
