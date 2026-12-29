use std::future::Future;
use std::time::{Duration, Instant};

use chrono::Utc;
use secrecy::ExposeSecret;
use tokio::time::{MissedTickBehavior, interval};
use tokio_util::sync::CancellationToken;

use super::account::{checking_client, claude_account_row};
use super::local::probe_local;
use super::nudger::Nudger;
use super::rows::{agy_row, claude_row, codex_row};
use crate::anthropic_cli::status::CliStatusDto;
use crate::api::handlers::health::probe::{self, ProbeState};
use crate::llm::openrouter::key_probe::{KeyProbe, probe_openrouter_key};
use crate::llm::provider::LocalEndpoint;
use crate::llm::{agy, codex};
use crate::machine_state::{Capability, CapabilityRow, Nudges, PROBE_PERIOD_SECS};
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use mike_base::analysis::rerank::ServerHealth;

fn wants(only: Option<&[Capability]>, capability: Capability) -> bool {
    only.is_none_or(|only| only.contains(&capability))
}

async fn when(wanted: bool, probe: impl Future<Output = Vec<CapabilityRow>>) -> Vec<CapabilityRow> {
    if wanted { probe.await } else { Vec::new() }
}

async fn claude_status(state: &AppState) -> CliStatusDto {
    state
        .anthropic_cli
        .status_cache
        .get_or_refresh(&state.anthropic_cli.cli)
        .await
}

async fn probe_claude(state: &AppState) -> Vec<CapabilityRow> {
    vec![claude_row(&claude_status(state).await)]
}

async fn probe_claude_account(state: &AppState) -> Vec<CapabilityRow> {
    let status = claude_status(state).await;
    let client = state.judge_llm.as_ref().and_then(checking_client);
    vec![claude_account_row(client.as_ref(), &status, Utc::now()).await]
}

async fn probe_codex() -> Vec<CapabilityRow> {
    vec![codex_row(&codex::login_status(codex::DEFAULT_BIN).await)]
}

async fn probe_agy() -> Vec<CapabilityRow> {
    vec![agy_row(&agy::login_status(agy::DEFAULT_BIN).await)]
}

async fn probe_openrouter(state: &AppState) -> Vec<CapabilityRow> {
    let base_url = state.config().steerer.openrouter_base_url.clone();
    let found = match state.openrouter_key() {
        Some(key) => probe_openrouter_key(&state.client, &base_url, key.expose_secret()).await,
        None => KeyProbe::Missing,
    };
    vec![found.capability_row()]
}

async fn probe_local_llm(state: &AppState) -> Vec<CapabilityRow> {
    let endpoint = LocalEndpoint::from_overlay(&state.in_force.settings());
    probe_local(&state.client, &endpoint, &endpoint.api_key()).await
}

async fn probe_embedder(state: &AppState) -> Vec<CapabilityRow> {
    let found =
        probe::probe_embedding(&state.embedding_service(), probe::CAPABILITY_PROBE_DEADLINE).await;
    let (ok, detail) = match found {
        ProbeState::Ok => (true, None),
        ProbeState::Failed => (
            false,
            Some("embedding server answered with an error".to_owned()),
        ),
        ProbeState::TimedOut => (false, Some("embedding server did not answer".to_owned())),
        ProbeState::NotConfigured => (false, Some("no embedding server configured".to_owned())),
    };
    vec![CapabilityRow::new(Capability::EmbedderEndpoint, ok, detail)]
}

async fn probe_reranker(state: &AppState) -> Vec<CapabilityRow> {
    let (ok, detail) = match state.rerank_service().health().await {
        ServerHealth::Ready => (true, None),
        ServerHealth::Off => (false, Some("reranker off".to_owned())),
        ServerHealth::Loading => (false, Some("reranker loading its model".to_owned())),
        ServerHealth::Unavailable(reason) => (false, Some(reason)),
    };
    vec![CapabilityRow::new(Capability::RerankerEndpoint, ok, detail)]
}

pub async fn run_pass(state: &AppState, only: Option<&[Capability]>) -> Vec<CapabilityRow> {
    let local = wants(only, Capability::LocalLlmEndpoint) || wants(only, Capability::LocalLlmKey);
    let found = tokio::join!(
        when(wants(only, Capability::ClaudeCli), probe_claude(state)),
        when(
            wants(only, Capability::ClaudeAccount),
            probe_claude_account(state)
        ),
        when(wants(only, Capability::CodexCli), probe_codex()),
        when(wants(only, Capability::AgyCli), probe_agy()),
        when(
            wants(only, Capability::OpenRouterKey),
            probe_openrouter(state)
        ),
        when(local, probe_local_llm(state)),
        when(
            wants(only, Capability::EmbedderEndpoint),
            probe_embedder(state)
        ),
        when(
            wants(only, Capability::RerankerEndpoint),
            probe_reranker(state)
        ),
    );
    [
        found.0, found.1, found.2, found.3, found.4, found.5, found.6, found.7,
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub const WORKER: crate::worker_state::WorkerSpec = crate::worker_state::WorkerSpec::new(
    "machine_probe",
    crate::worker_state::Cadence::Every(Duration::from_secs(PROBE_PERIOD_SECS)),
);

pub fn spawn(state: &AppState) {
    let Some(persist) = state.persist().cloned() else {
        tracing::debug!("machine probe: no persistence, not spawning");
        return;
    };
    let state = state.clone();
    let shutdown = state.shutdown();
    state.tracker().spawn(async move {
        run(&state, &persist, Nudges::global(), shutdown).await;
    });
}

enum Wake {
    Stop,
    Pass(Option<Vec<Capability>>),
    Skip,
}

async fn wake(
    ticker: &mut tokio::time::Interval,
    nudges: &Nudges,
    nudger: &mut Nudger,
    shutdown: &CancellationToken,
) -> Wake {
    tokio::select! {
        biased;
        () = shutdown.cancelled() => Wake::Stop,
        _ = ticker.tick() => Wake::Pass(None),
        () = nudges.arrived() => {
            let admitted = nudger.admit(nudges.take(), Instant::now());
            if admitted.is_empty() { Wake::Skip } else { Wake::Pass(Some(admitted)) }
        }
    }
}

async fn record(
    persist: &PersistHandle,
    rows: &[CapabilityRow],
    worker: &crate::worker_state::WorkerRecord,
) {
    let pass =
        crate::worker_state::Ran::scheduled(false, crate::worker_state::DueReason::Scheduled);
    match persist.record_capabilities(rows).await {
        Ok(()) => worker.ran(pass).await,
        Err(error) => {
            tracing::warn!(%error, "machine probe: capabilities could not be recorded");
            worker.failed(&error.to_string(), pass).await;
        }
    }
}

async fn record_settings(persist: &PersistHandle) {
    let Some(machine) = persist.host_machine() else {
        return;
    };
    let (settings, held, capabilities) = tokio::join!(
        persist.fetch_settings(),
        persist.machine_now(machine),
        persist.capabilities()
    );
    let (Ok(settings), Ok(held)) = (settings, held) else {
        return;
    };
    let held = held.map(|machine| machine.roles).unwrap_or_default();
    let policy = crate::llm::provider::current();
    let rows = super::setting_rows(&settings, &policy, &capabilities, &held);
    if rows.is_empty() {
        return;
    }
    if let Err(error) = persist.record_capabilities(&rows).await {
        tracing::warn!(%error, "machine probe: setting capabilities could not be recorded");
    }
}

async fn run(
    state: &AppState,
    persist: &PersistHandle,
    nudges: &Nudges,
    shutdown: CancellationToken,
) {
    let worker = crate::worker_state::record(Some(persist), WORKER).await;
    let mut nudger = Nudger::default();
    let mut ticker = interval(Duration::from_secs(PROBE_PERIOD_SECS));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let only = match wake(&mut ticker, nudges, &mut nudger, &shutdown).await {
            Wake::Stop => return,
            Wake::Skip => continue,
            Wake::Pass(only) => only,
        };
        worker.started();
        let rows = tokio::select! {
            () = shutdown.cancelled() => return,
            rows = run_pass(state, only.as_deref()) => rows,
        };
        nudger.observe(&rows);
        record(persist, &rows, &worker).await;
        record_settings(persist).await;
    }
}
