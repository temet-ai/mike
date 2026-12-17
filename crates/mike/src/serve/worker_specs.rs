use crate::worker_state::WorkerSpec;

pub(crate) const SCHEDULED_JOB_PREFIX: &str = "scheduled_job:";

pub(crate) static WORKERS: &[WorkerSpec] = &[
    crate::lesson_worker::WORKER,
    crate::lesson_worker::cache_worker::WORKER,
    crate::lesson_worker::consolidation_worker::WORKER,
    crate::resync::worker::WORKER,
    crate::settings::running_services::WORKER,
    crate::embed_worker::WORKER,
    crate::embed_worker::knowledge::WORKER,
    crate::knowledge_scan::WORKER,
    crate::semantic::worker::WORKER,
    crate::judge_worker::spawn::WORKER,
    crate::dossier::worker::WORKER,
    crate::analysis::phrase_worker::WORKER,
    crate::memory_keeper::worker::WORKER,
    crate::steerer::structural::wiring_worker::WORKER,
    crate::quiescence_worker::WORKER,
    crate::quiescence_worker::proposer_tick::WORKER,
    crate::injected_replay::store::WORKER,
    crate::steerer::reply_label::demotion::WORKER,
    crate::judge_worker::session_poll::WORKER,
    crate::mailbox_reaper::WORKER,
    crate::mail_outbox::worker::WORKER,
    crate::work_registry_worker::WORKER,
    crate::roster_worker::WORKER,
    crate::conditions::worker::WORKER,
    crate::eval_metrics::WORKER,
    crate::eval_metrics::ROLLUP,
    crate::cross_session::WORKER,
    crate::channel_link_sweep::WORKER,
    crate::proxy::remote_control::repush::WORKER,
    crate::workspace_reaper::WORKER,
    crate::session_state::sweep::WORKER,
    crate::launch::fleet::display::WORKER,
    crate::launch::fleet::retrospective_worker::WORKER,
    crate::change_record::watch::supervisor::WORKER,
    crate::change_record::code_scan::WORKER,
    crate::launch::fleet::brief_version::WORKER,
    crate::launch::cli::startup::WORKER,
    crate::retention_worker::WORKER,
    crate::project_reconcile::WORKER,
    crate::seat_memory_worker::WORKER,
    crate::cache_breaks::WORKER,
    crate::wright::watch::WORKER,
    crate::wright::remedies::WORKER,
    crate::wright::investigate::worker::WORKER,
    crate::wright::repair::WORKER,
    crate::wright::followups::WORKER,
    crate::wright::conversation::worker::WORKER,
    crate::api::handlers::health::stored::WORKER,
    crate::machine_probe::WORKER,
    crate::db_cost::WORKER,
    crate::search_events::worker::WORKER,
    crate::analysis::rerank::warmup::WORKER,
    crate::rerank_nightly::WORKER,
    crate::rerank_nightly::PAIRS,
    crate::judge_worker::supply_verdict::WORKER,
    crate::project_review::worker::WORKER,
    crate::session_jobs::TURN,
    crate::session_jobs::SESSION,
    crate::session_jobs::FOLLOWUP,
    crate::session_jobs::INTAKE,
    crate::session_jobs::STEER,
    crate::session_jobs::DELIVERY,
    crate::session_jobs::GUARD,
    crate::session_jobs::REPLY,
    crate::session_jobs::PROPOSAL,
];

pub(crate) fn scheduled_job_name(job: &str) -> String {
    format!("{SCHEDULED_JOB_PREFIX}{job}")
}

pub(crate) fn expected_names() -> Vec<String> {
    WORKERS
        .iter()
        .map(|spec| spec.name.to_owned())
        .chain(
            crate::scheduled_jobs::JOBS
                .iter()
                .map(|job| scheduled_job_name(job.name)),
        )
        .collect()
}

#[cfg(test)]
#[path = "worker_specs_tests.rs"]
mod tests;
