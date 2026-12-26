pub(crate) mod drain;
mod feature_choice;
mod listeners;
mod machine_join;
mod observability_tasks;
mod shutdown;
mod startup_sequence;
pub(crate) mod state_boot;
mod state_live;
pub(crate) mod tracing_init;
pub(crate) mod worker_specs;
mod workers;

pub(crate) use mike_setup::serve::listener_policy;

use anyhow::Context;

use drain::{TRACKER_DRAIN_TIMEOUT, drain_tracker};

use crate::config::{self, CliOverrides};
use crate::state::AppState;
use crate::store::persistence::capture_retry;
use crate::store::persistence::pool_classes::PoolClass;

pub async fn run(overrides: CliOverrides) -> anyhow::Result<()> {
    let mut config = config::load(overrides).context("failed to load configuration")?;
    listener_policy::validate(&config)?;
    let owner = crate::stack::DaemonOwner::acquire_unless_smoke_run(&config)?;
    config.instance_id = owner.identity.instance_id.clone();
    config.boot_generation = owner.identity.generation.to_string();
    let tracing_guards = tracing_init::init_tracing_and_log_startup(&config)?;

    let shutdown = tokio_util::sync::CancellationToken::new();
    let control = owner
        .owns_installation
        .then(|| crate::stack::ControlServer::bind(&owner, shutdown.clone()))
        .transpose()?;
    let state = AppState::new_with_shutdown(config, shutdown.clone())
        .await
        .context("failed to initialize app state")?;
    crate::lesson_delivery::hooks::install(&state);
    crate::recall_injector::recall_topics::start(&state).await;
    if shutdown.is_cancelled() {
        let drained = drain_tracker(state.tracker(), TRACKER_DRAIN_TIMEOUT).await;
        tracing_init::flush_otel(tracing_guards.otel_provider);
        return drained.into_result(TRACKER_DRAIN_TIMEOUT);
    }
    let persist = state.persist().cloned();
    machine_join::join_then(persist.as_ref(), machine_join::join_host, || {
        serve_joined(state, control, owner, tracing_guards)
    })
    .await
}

async fn serve_joined(
    state: AppState,
    control: Option<crate::stack::ControlServer>,
    owner: crate::stack::DaemonOwner,
    tracing_guards: tracing_init::TracingGuards,
) -> anyhow::Result<()> {
    let background = state.on_pool_class(PoolClass::Background);
    let boot_id = startup_sequence::run_startup_sequence(&background).await;
    machine_join::start_heartbeat(&background, boot_id).await;
    state_live::start(&background).await;
    workers::spawn_background_workers_unless_smoke_run(&background);
    let observability = observability_tasks::spawn_observability_tasks(&background);
    let task_tracker = state.tracker();
    let request_store = state.store.clone();

    let service_token = state.service_token().clone();
    let persist = state.persist().cloned();
    let captured_on = persist.clone();
    let targets =
        machine_join::bind_when_joined(persist.as_ref(), || listeners::bind_and_log(state)).await?;
    announce_ownership(control.as_ref(), &service_token, &targets, &owner)?;

    let served = shutdown::serve_until_shutdown(targets).await;
    state_boot::stop_writer();
    served?;

    log_shutting_down();
    capture_retry::hurry_retries_at_stop();

    observability_tasks::wait_for_observability_tasks(observability).await;

    let drained = drain::finish_captures(&request_store, task_tracker, TRACKER_DRAIN_TIMEOUT).await;

    let lost = capture_retry::retries_lost_at_stop(drain::RETRIES_TIMEOUT).await;
    drain::finish_decisions(captured_on.as_ref()).await;

    tracing_init::flush_otel(tracing_guards.otel_provider);

    drained.into_result(TRACKER_DRAIN_TIMEOUT)?;
    drain::none_lost(lost)?;
    log_shutdown_complete();
    Ok(())
}

fn announce_ownership(
    control: Option<&crate::stack::ControlServer>,
    service_token: &crate::service_token::ServiceToken,
    targets: &listeners::ServeTargets,
    owner: &crate::stack::DaemonOwner,
) -> anyhow::Result<()> {
    let Some(control) = control else {
        tracing::info!(
            "smoke-run: not taking installation ownership, the control socket or the service token"
        );
        return Ok(());
    };
    publish_service_token(service_token, targets, &owner.spec.paths.state_dir);
    control.mark_ready(targets.bound_addresses()?)?;
    Ok(())
}

fn publish_service_token(
    token: &crate::service_token::ServiceToken,
    targets: &listeners::ServeTargets,
    state_dir: &std::path::Path,
) {
    match targets.inspect_listener.local_addr() {
        Ok(addr) => {
            crate::service_token::publish_to_state_dir(token, state_dir, addr.port());
        }
        Err(e) => tracing::warn!(error = %e, "service token not published: inspect port unknown"),
    }
}

fn log_shutting_down() {
    tracing::info!("shutting down");
}

fn log_shutdown_complete() {
    tracing::info!("shutdown complete");
}
