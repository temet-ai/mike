use super::*;
use crate::config::load::redact_url;

pub mod capture_outage;
pub mod database_row;
pub mod dto;
pub mod facts;
#[cfg(test)]
mod fixture_tests;
pub mod gap;
pub mod judge;
pub mod probe;
pub mod rerank;
#[cfg(test)]
pub mod rerank_tests;
pub mod state_section;
pub mod stored;
#[cfg(test)]
pub mod unrecorded_captures_tests;
pub mod vector_models;

pub use dto::*;
pub use probe::ProbeState;
pub use rerank::{RerankHealth, RerankRowState, rerank_health};
pub use stored::spawn_health_refresher;

#[cfg(any(test, feature = "test-seams"))]
pub async fn refresh_health_now(state: &AppState) {
    stored::refresh_once(state).await;
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn refresh_capture_outage_now(state: &AppState) {
    stored::note_capture_outage(state).await;
}

#[cfg(any(test, feature = "test-seams"))]
pub fn capture_outage_notices() -> std::sync::mpsc::Receiver<String> {
    capture_outage::install_test_sink()
}

pub const CAPTURE_STALL_TRAFFIC_WINDOW_SECS: i64 = 120;

pub const CAPTURE_STALL_WRITE_AGE_SECS: i64 = 120;
pub const CAPTURE_STALL_STARTUP_GRACE_SECS: u64 = 30;

pub async fn health_route(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Json<HealthResponse> {
    let user_agent = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok());
    crate::machine_probe::note_sidecar(&state, user_agent);
    health(State(state)).await
}

pub struct Gathered {
    pub embedding: EmbeddingHealth,
    pub persistence: PersistenceHealth,
    pub llm: SteeringHealth,
    pub judge: JudgeHealth,
    pub capture_gap: gap::CaptureGapHealth,
    pub db_cost_report: Option<std::sync::Arc<crate::db_cost::report::DbCostReport>>,
    pub alerts: crate::mike_state::Alerts,
}

pub async fn gather(state: &AppState) -> Gathered {
    let stored = stored::current();
    let now = chrono::Utc::now();
    let service = state.embedding_service();
    let (embedding_state, persistence_state, capture) = tokio::join!(
        probe::probe_embedding(&service, probe::LIVE_PROBE_DEADLINE),
        probe::probe_persistence(state.persist(), probe::LIVE_PROBE_DEADLINE),
        probe::probe_latest_capture(state.persist(), probe::LIVE_PROBE_DEADLINE),
    );
    let embedding = embedding_health(state, &stored, embedding_state, now);
    let persistence = persistence_health(state, persistence_state, capture);
    let llm = steering_health(state);
    let judge = judge::judge_health(state);
    let capture_gap = gap::current(&stored, now);
    let db_cost_report = crate::db_cost::current();
    let probes = probes_of(state, &embedding, &persistence, &llm, &judge, &capture_gap);
    let alerts = alerts_now(&probes, db_cost_report.as_deref(), now);
    Gathered {
        embedding,
        persistence,
        llm,
        judge,
        capture_gap,
        db_cost_report,
        alerts,
    }
}

pub async fn health(State(state): State<AppState>) -> Json<HealthResponse> {
    let Gathered {
        embedding,
        persistence,
        llm,
        judge,
        capture_gap,
        db_cost_report,
        alerts,
    } = gather(&state).await;
    let db_cost = crate::db_cost::health::health_section(db_cost_report.as_deref());
    let state_health = crate::state_store::health::health();
    let section = state_section::build(
        &state.in_force.load(),
        &crate::mike_state::cache().current(),
        &alerts,
        chrono::Utc::now(),
    );

    Json(HealthResponse {
        instance: InstanceHealth {
            instance_id: state.config().instance_id.clone(),
            boot_generation: state.config().boot_generation.clone(),
        },
        status: alerts.status,
        embedding,
        rerank: rerank_health(&state),
        persistence,
        capture_gap,
        unrecorded_captures: crate::store::persistence::capture_retry::health(),
        unrecorded_state_writes: state_health.unrecorded_state_writes,
        state_read_timeouts: state_health.state_read_timeouts,
        llm,
        judge,
        db_cost,
        build: BuildIdentity::current(),
        process: ProcessIdentity::from_uptime(state.started_at.elapsed()),
        state: section,
    })
}

fn alerts_now(
    probes: &facts::Probes,
    db_cost: Option<&crate::db_cost::report::DbCostReport>,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::mike_state::Alerts {
    let probes = facts::Probes {
        database_load: db_cost
            .is_some_and(|report| report.status == crate::db_cost::report::ReportStatus::Degraded),
        ..probes.clone()
    };
    facts::note(&probes, now);
    crate::mike_state::evaluate(
        &crate::mike_state::cache().current(),
        &crate::mike_state::local::snapshot(),
        now,
    )
    .with_work(&crate::mike_state::work::current(), now)
}

fn probes_of(
    state: &AppState,
    embedding: &EmbeddingHealth,
    persistence: &PersistenceHealth,
    llm: &SteeringHealth,
    judge: &JudgeHealth,
    capture_gap: &gap::CaptureGapHealth,
) -> facts::Probes {
    facts::Probes {
        persistence_enabled: persistence.enabled,
        persistence: Some(persistence.reachable_state),
        capture_stalled: persistence.capture_stalled,
        capture_fix: persistence.fix.clone(),
        embedding_available: state.embedding_service().is_enabled(),
        embedding: Some(embedding.reachable_state),
        embedding_url: embedding.url.clone(),
        llm_failures: llm.consecutive_failures,
        llm_failures_degrade: state.in_force.settings().health_llm_failures_degrade_status,
        judge_backlog: judge.backlog_alarm,
        capture_gap: capture_gap.alarm,
        database_load: false,
        vector_models: Some(vector_models_probe(state)),
        rerank_failing_since: state.rerank_service().status().failing_since,
    }
}

fn vector_models_probe(state: &AppState) -> vector_models::VectorModelsProbe {
    let embedding = state.embedding_service();
    vector_models::VectorModelsProbe {
        enabled: embedding.is_enabled(),
        status: embedding.record_status(),
        report: state.knowledge_state().semantic().load().record.clone(),
    }
}

pub async fn observe(state: &AppState) {
    let stored = stored::current();
    let now = chrono::Utc::now();
    let service = state.embedding_service();
    let (embedding_state, persistence_state, capture) = tokio::join!(
        probe::probe_embedding(&service, probe::LIVE_PROBE_DEADLINE),
        probe::probe_persistence(state.persist(), probe::LIVE_PROBE_DEADLINE),
        probe::probe_latest_capture(state.persist(), probe::LIVE_PROBE_DEADLINE),
    );
    let embedding = embedding_health(state, &stored, embedding_state, now);
    let persistence = persistence_health(state, persistence_state, capture);
    let llm = steering_health(state);
    let judge = judge::judge_health(state);
    let capture_gap = gap::current(&stored, now);
    let probes = probes_of(state, &embedding, &persistence, &llm, &judge, &capture_gap);
    let report = crate::db_cost::current();
    alerts_now(&probes, report.as_deref(), now);
}

fn embedding_health(
    state: &AppState,
    stored: &stored::StoredSections,
    reachable_state: ProbeState,
    now: chrono::DateTime<chrono::Utc>,
) -> EmbeddingHealth {
    let turns = stored.turns.as_ref();
    EmbeddingHealth {
        knowledge: stored
            .knowledge
            .as_ref()
            .map_or(serde_json::Value::Null, |section| section.value.clone()),
        url: redact_url(&state.embedding_service().url()),
        reachable: reachable_state == ProbeState::Ok,
        reachable_state,
        closed_unembedded_turns: turns.and_then(|section| section.value.closed_unembedded),
        open_unembedded_turns: turns.and_then(|section| section.value.open_unembedded),
        knowledge_age_secs: stored
            .knowledge
            .as_ref()
            .map(|section| section.age_secs(now)),
        turns_age_secs: turns.map(|section| section.age_secs(now)),
    }
}

fn persistence_health(
    state: &AppState,
    reachable_state: ProbeState,
    capture: (ProbeState, Option<chrono::DateTime<chrono::Utc>>),
) -> PersistenceHealth {
    let enabled = state.persist().is_some();
    let (capture_probe_state, newest) = capture;
    let capture_write_age_secs = newest.map(|at| (chrono::Utc::now() - at).num_seconds().max(0));
    let held = state
        .persist()
        .and_then(|persist| persist.latest_capture_held_at());
    let capture_stalled = compute_capture_stalled(
        enabled,
        state.last_capturable_request_at(),
        newest_handled_age_secs(newest, held, chrono::Utc::now()),
        state.started_at.elapsed().as_secs(),
        chrono::Utc::now(),
    );
    PersistenceHealth {
        enabled,
        reachable: reachable_state == ProbeState::Ok,
        reachable_state,
        capture_probe_state,
        latest_capture_write_at: newest.map(|at| at.to_rfc3339()),
        capture_write_age_secs,
        capture_stalled,
        fix: capture_stall_fix(capture_stalled, capture_write_age_secs),
    }
}

/// Age of the newest request that was written or is held in memory on purpose.
pub fn newest_handled_age_secs(
    written: Option<chrono::DateTime<chrono::Utc>>,
    held: Option<chrono::DateTime<chrono::Utc>>,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<i64> {
    written.max(held).map(|at| (now - at).num_seconds().max(0))
}

pub fn capture_stall_fix(stalled: bool, capture_write_age_secs: Option<i64>) -> Option<String> {
    if !stalled {
        return None;
    }
    let silence = match capture_write_age_secs {
        Some(age) => format!("the newest captured request is {age}s old"),
        None => "no request has been captured since the proxy started".to_owned(),
    };
    Some(format!(
        "Requests that must be captured reached the proxy in the last \
         {CAPTURE_STALL_TRAFFIC_WINDOW_SECS}s but {silence}: the capture write path is \
         stalled. Check .deploy/proxy.log for persistence errors and /api/db-cost for a \
         saturated pool, then redeploy with ./scripts/start-proxy.sh"
    ))
}

fn steering_health(state: &AppState) -> SteeringHealth {
    use secrecy::ExposeSecret;
    let health = crate::llm::health::snapshot();
    let (last_failure_status, last_failure_at) = health
        .last_failure
        .as_ref()
        .map(|failure| (failure.status, Some(failure.at.to_rfc3339())))
        .unwrap_or_default();
    SteeringHealth {
        key_configured: state
            .openrouter_key()
            .is_some_and(|key| !key.expose_secret().is_empty()),
        consecutive_failures: health.consecutive_failures,
        last_failure_status,
        last_failure_at,
    }
}

pub fn compute_capture_stalled(
    persistence_enabled: bool,
    last_capturable_request_at: Option<chrono::DateTime<chrono::Utc>>,
    capture_write_age_secs: Option<i64>,
    uptime_secs: u64,
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    if !persistence_enabled {
        return false;
    }
    let traffic_recent = last_capturable_request_at
        .is_some_and(|t| (now - t).num_seconds() <= CAPTURE_STALL_TRAFFIC_WINDOW_SECS);
    if !traffic_recent {
        return false;
    }
    match capture_write_age_secs {
        Some(age) => age > CAPTURE_STALL_WRITE_AGE_SECS,
        None => uptime_secs > CAPTURE_STALL_STARTUP_GRACE_SECS,
    }
}

pub fn is_permanent_steering_failure(status: Option<u16>) -> bool {
    matches!(status, Some(401) | Some(402) | Some(403))
}

pub fn describe_steering_failure(
    detail: &crate::llm::health::LlmFailureDetail,
) -> (String, String) {
    match detail.status {
        Some(402) => (
            "the last evaluation call returned HTTP 402 (payment required) — the OpenRouter \
             account is out of credit"
                .to_owned(),
            "OpenRouter key has no credit — top up the account or rotate the key at \
             /settings/integrations"
                .to_owned(),
        ),
        Some(status @ (401 | 403)) => (
            format!(
                "the last evaluation call returned HTTP {status} — the OpenRouter key was \
                 rejected"
            ),
            "OpenRouter key is invalid or revoked — rotate it at /settings/integrations".to_owned(),
        ),
        Some(status) => (
            format!("the last evaluation call returned HTTP {status}"),
            "Check the OpenRouter key at /settings/integrations and the steerer model \
             at /settings/steering"
                .to_owned(),
        ),
        None => (
            format!("the last evaluation call failed: {}", detail.message),
            "Check OpenRouter connectivity and the steerer model at /settings/steering".to_owned(),
        ),
    }
}
