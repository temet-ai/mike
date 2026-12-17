use crate::mike_state::{ReloadCause, boot_live, cache, credit, work};
use crate::state::AppState;
use crate::worker_state::hours;

pub(super) async fn start(state: &AppState) {
    if state.config().smoke_run {
        return;
    }
    let Some(persist) = state.persist().cloned() else {
        return;
    };
    if let Err(error) = state.in_force.reload(&persist, ReloadCause::Reload).await {
        tracing::warn!(error = %error, "settings in force not reloaded after the machine joined");
    }
    credit::install_sink(&persist);
    boot_live::set_expected_workers(super::worker_specs::expected_names());
    let shutdown = state.shutdown();
    let tracker = state.tracker();
    tracker.spawn(boot_live::run(
        persist.clone(),
        state.in_force.clone(),
        shutdown.clone(),
    ));
    tracker.spawn(cache::run_refresher(
        persist.clone(),
        state.in_force.clone(),
        shutdown.clone(),
    ));
    tracker.spawn(work::run(persist.clone(), shutdown.clone()));
    if let Some(machine) = persist.host_machine() {
        tracker.spawn(hours::run_flusher(persist, machine, shutdown));
    }
}
