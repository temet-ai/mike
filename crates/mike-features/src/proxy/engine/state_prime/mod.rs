mod evicted;
pub(crate) mod filter_replay;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bytes::Bytes;
use futures::future::BoxFuture;
use uuid::Uuid;

use super::mutation_stages::{MutationStageParams, run_mutation_stages};
use crate::config::ProxyConfig;
use crate::extract::signals::RequestSignals;
use crate::feature_toggles::ResolvedToggles;
use crate::injection::Admission;
use crate::state::AppState;
use crate::state_store::{MemoRow, MemoSource, REQUEST_PRIME_BUDGET, SessionRows, session_memos};
use crate::store::models::{ReminderSource, RequestId, SystemReminder};
use crate::store::persistence::PersistError;
use crate::wire::manifest::{StageEntry, StageOutcome};
use crate::wire::system_reminder::{Producer, block};

pub(crate) struct Stalls;

impl MemoSource for Stalls {
    fn load_session(&self, _session: Uuid) -> BoxFuture<'_, Result<SessionRows, PersistError>> {
        Box::pin(futures::future::pending())
    }
}

#[derive(Default)]
pub(crate) struct Rows {
    pub memos: Vec<MemoRow>,
    pub loads: AtomicUsize,
}

impl Rows {
    pub fn loads(&self) -> usize {
        self.loads.load(Ordering::SeqCst)
    }
}

impl MemoSource for Rows {
    fn load_session(&self, session: Uuid) -> BoxFuture<'_, Result<SessionRows, PersistError>> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        let session = session.to_string();
        let memos = self
            .memos
            .iter()
            .filter(|row| row.session == session)
            .cloned()
            .collect();
        Box::pin(async move {
            Ok(SessionRows {
                memos,
                held: Default::default(),
            })
        })
    }
}

pub(crate) fn steerer_reminder() -> SystemReminder {
    SystemReminder {
        source: ReminderSource::Steerer {
            kind: "verifier".to_owned(),
            intervention_uuid: Uuid::new_v4().to_string(),
            advisory: false,
        },
        payload: block(Producer::Steering, "check the narrow test first"),
    }
}

fn request_body() -> Bytes {
    Bytes::from_static(
        br#"{"model":"claude-opus-5","stream":true,"system":[{"type":"text","text":"x-anthropic-billing-header: cch=aaa"},{"type":"text","text":"You are Claude Code."},{"type":"text","text":"project guidance here"}],"messages":[{"role":"user","content":[{"type":"text","text":"run the narrow check"}]}]}"#,
    )
}

async fn stages_on() -> anyhow::Result<AppState> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.self_identity_reminder = true;
    toggles.workspace_briefing = true;
    toggles.repeated_notices = true;
    state.in_force.set_toggles(toggles);
    Ok(state)
}

struct Prepared {
    body: Bytes,
    signals: RequestSignals,
    toggles: Arc<ResolvedToggles>,
}

pub(crate) async fn request_signals(
    state: &AppState,
    session: &str,
    body: &Bytes,
) -> anyhow::Result<RequestSignals> {
    let (parts, ()) = axum::http::Request::builder()
        .method("POST")
        .uri("https://api.anthropic.com/v1/messages")
        .header("x-claude-code-session-id", session)
        .body(())?
        .into_parts();
    RequestSignals::from_parts_and_body(&parts, body, state)
        .await
        .map_err(|miss| anyhow::anyhow!("no signals for {session}: {miss:?}"))
}

async fn prepare(state: &AppState, session: &str) -> anyhow::Result<Prepared> {
    let body = request_body();
    let signals = request_signals(state, session, &body).await?;
    let toggles = state.resolve_session_toggles(session);
    Ok(Prepared {
        body,
        signals,
        toggles,
    })
}

async fn run(state: &AppState, prepared: &Prepared) -> Vec<StageEntry> {
    let outcome = run_mutation_stages(MutationStageParams {
        state,
        body_bytes: &prepared.body,
        session_toggles: &prepared.toggles,
        signals: &prepared.signals,
        request_id: RequestId::next(),
    })
    .await;
    assert!(outcome.injected_reminders.is_empty());
    outcome.manifest.finish(String::new()).stages
}

fn outcome_of(stages: &[StageEntry], stage: &str) -> Option<(StageOutcome, String)> {
    stages
        .iter()
        .find(|entry| entry.stage == stage)
        .map(|entry| (entry.outcome, entry.reason_code.clone()))
}

#[tokio::test]
async fn new_session_waits_at_most_50ms_and_adds_no_block() -> anyhow::Result<()> {
    let state = stages_on().await?;
    tokio::time::pause();

    session_memos().install_source(Arc::new(Rows::default()));
    let control_session = Uuid::new_v4().to_string();
    let control = run(&state, &prepare(&state, &control_session).await?).await;
    assert!(session_memos().is_known(&control_session));

    session_memos().install_source(Arc::new(Stalls));
    let session = Uuid::new_v4().to_string();
    let prepared = prepare(&state, &session).await?;
    let started = tokio::time::Instant::now();
    let stages = run(&state, &prepared).await;
    let waited = started.elapsed();

    assert!(waited >= REQUEST_PRIME_BUDGET, "gave up after {waited:?}");
    assert!(waited < Duration::from_millis(60), "waited {waited:?}");
    assert!(!session_memos().is_known(&session));
    assert_eq!(
        outcome_of(&stages, "workspace_briefing"),
        Some((
            StageOutcome::Unchanged,
            "workspace_briefing_state_unknown".to_owned()
        ))
    );
    assert_eq!(
        outcome_of(&stages, "repeated_notices"),
        Some((
            StageOutcome::Unchanged,
            "repeated_notices_state_unknown".to_owned()
        ))
    );
    assert_eq!(
        state
            .injection_gate
            .admit_for_request(&session, &steerer_reminder(), &[]),
        Admission::DeliverWakeThrottled
    );
    assert_eq!(
        state
            .injection_gate
            .admit_for_request(&control_session, &steerer_reminder(), &[]),
        Admission::DeliverAndWake
    );
    let identity = outcome_of(&stages, "self_identity");
    assert!(identity.is_some(), "stages: {stages:?}");
    assert_eq!(identity, outcome_of(&control, "self_identity"));
    Ok(())
}
