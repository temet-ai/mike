pub use mike_base::parts::*;

use crate::state::AppState;
use crate::worker_state::WorkerSpec;

#[cfg(test)]
mod tests;

pub(crate) fn all() -> Vec<Part<AppState>> {
    vec![
        crate::rerank_nightly::part(),
        crate::dossier::part::part(),
        crate::decisions_view::part::part(),
        crate::finish_checks::part(),
        crate::point_evidence::part(),
        mike_features::judge_worker::part::part(),
        crate::api::improvement::repeats::part(),
        crate::lesson_proposer::finish_checks::part::part(),
        crate::decision_labels::part(),
        crate::lesson_evidence::part::part(),
        crate::lesson_receipts::part(),
        crate::api::lesson_delivery::part(),
        crate::local_answers::part(),
        crate::prompt_assistant::part(),
        crate::api::tether_tools::part(),
        crate::project_pairs::part(),
        crate::api::scheduled_job_report::part(),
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
