pub mod ac2_demo;
pub mod anchor;
pub mod arming;
pub mod checklist_point;
pub mod commit_message;
pub mod correction_classifier;
pub mod criteria_contract;
pub mod criteria_point;
pub mod criteria_source_point;
pub mod decisions_loop;
pub mod ended_on_point;
pub mod enrolment_hook;
pub mod fleet;
pub mod gate;
pub mod guard;
#[cfg(any(test, feature = "test-seams"))]
pub use guard::test_seams as guard_test_seams;
pub mod inject;
pub mod intake_criteria;
pub mod model_catalogue;
pub mod note_gate;
pub mod note_policy;
pub mod precheck;
pub mod prod_point;
pub mod refocus;
pub mod registry;
pub mod reply_label;
pub mod rollout_params;
pub mod rule_check;
pub mod service;
pub mod stage;
pub mod steer_author;
pub mod step_class_point;
pub mod structural;
pub mod verdict;
pub mod verifier;
pub mod verifier_precheck;

use crate::state::AppState;
use crate::worker_state::{Cadence, Skip, WorkerSpec};

pub const WORKER: WorkerSpec = WorkerSpec::new("steerer_fleet", Cadence::Event { backstop: None });

pub fn spawn_steerer_fleet(state: &AppState) {
    crate::llm::limiter::install_runtime(state.in_force.clone(), state.llm_usage_sink.clone());

    let config = state.config().steerer.clone();
    let llm = build_openrouter_client(state, &config);
    spawn_steerer_fleet_with(state, config, llm);
}

pub fn spawn_steerer_fleet_with(
    state: &AppState,
    config: crate::config::steerer::SteererConfig,
    llm: Option<crate::llm::OpenRouterClient>,
) {
    let Some(llm) = llm else {
        crate::worker_state::declined(state.persist(), WORKER, Skip::NoClient);
        return;
    };

    let args = fleet_args_from_state(state, config, llm);
    state.tracker.spawn(async move {
        fleet::run_fleet(args).await;
    });

    tracing::info!("steerer fleet: spawned");
}

fn build_openrouter_client(
    state: &AppState,
    config: &crate::config::steerer::SteererConfig,
) -> Option<crate::llm::OpenRouterClient> {
    match crate::llm::OpenRouterClient::new(
        String::new(),
        config.model.clone(),
        Some(config.openrouter_base_url.clone()),
        Some(std::time::Duration::from_secs(config.request_timeout_secs)),
    ) {
        Ok(client) => Some(
            client
                .with_attribution(crate::llm::LlmRole::Steerer, state.llm_usage_sink.as_ref())
                .with_live_settings(crate::settings::steerer_live_source(&state.in_force)),
        ),
        Err(e) => {
            tracing::warn!(error = %e, "steerer fleet: failed to build LLM client — not spawning");
            None
        }
    }
}

fn fleet_args_from_state(
    state: &AppState,
    config: crate::config::steerer::SteererConfig,
    llm: crate::llm::OpenRouterClient,
) -> fleet::FleetArgs {
    fleet::FleetArgs {
        rx: state.event_tx.subscribe(),
        event_tx: state.event_tx.clone(),
        store: state.store.clone(),
        persist: state.persist.clone(),
        steerer_registry: state.steerer_registry.clone(),
        toggles: state.in_force.clone(),
        llm,
        key_slot: state.steerer_openrouter_key.clone(),
        config,
        shutdown: state.shutdown.clone(),
        remote_control_streams: state.remote_control_streams.clone(),
        injection_gate: state.injection_gate.clone(),
        settings: state.in_force.clone(),
        live_config: Some(state.live_config.clone()),
    }
}
