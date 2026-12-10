use crate::store::persistence::proxy_repo::ProxyPersist as _;
use std::time::Duration;

use crate::feature_toggles::ResolvedToggles;
use crate::state::AppState;
use crate::store::models::{RequestId, is_fallback};
use crate::store::persistence::PersistHandle;

const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterceptOutcome {
    WeaselCorrection,
    NotScannedBuffered,
}

impl InterceptOutcome {
    pub const fn code(self) -> &'static str {
        match self {
            Self::WeaselCorrection => "weasel_correction",
            Self::NotScannedBuffered => "not_scanned_buffered",
        }
    }
}

#[derive(Debug, Clone)]
pub struct InterceptEvidence {
    session_id: String,
    request_id: RequestId,
    outcome: InterceptOutcome,
    subject: Option<String>,
}

impl InterceptEvidence {
    pub fn new(
        session_id: &str,
        request_id: RequestId,
        outcome: InterceptOutcome,
        subject: Option<String>,
    ) -> Self {
        Self {
            session_id: session_id.to_owned(),
            request_id,
            outcome,
            subject,
        }
    }
}

pub fn guarded_by_client(session_id: &str) -> bool {
    crate::client_stages::serves(session_id, crate::client_stages::WEASEL_GUARD)
}

pub fn weasel_armed(toggles: &ResolvedToggles, session_id: &str) -> bool {
    toggles.weasel_intercept
        && !toggles
            .features
            .get::<crate::features_settings::WeaselOverlay>()
            .forbidden_words
            .is_empty()
        && !guarded_by_client(session_id)
}

pub fn spawn_record(state: &AppState, evidence: InterceptEvidence) {
    let state = state.clone();
    let tracker = state.tracker.clone();
    crate::observability::spans::spawn_tracked(&tracker, async move {
        record(&state, &evidence).await;
    });
}

pub fn note_unscanned_buffered(
    state: &AppState,
    toggles: &ResolvedToggles,
    upstream_succeeded: bool,
    session_id: &str,
    request_id: RequestId,
) {
    if upstream_succeeded && weasel_armed(toggles, session_id) {
        spawn_record(
            state,
            InterceptEvidence::new(
                session_id,
                request_id,
                InterceptOutcome::NotScannedBuffered,
                None,
            ),
        );
    }
}

fn warn_not_written(evidence: &InterceptEvidence, reason: &str) {
    tracing::warn!(
        session_id = %evidence.session_id,
        outcome = evidence.outcome.code(),
        reason,
        "response intercept evidence not written"
    );
}

async fn insert_row(
    persist: &PersistHandle,
    session_uuid: uuid::Uuid,
    evidence: &InterceptEvidence,
) -> Result<u64, String> {
    let raw_id = evidence.request_id.as_u64();
    let request_id = (!is_fallback(raw_id)).then_some(raw_id as i64);
    let (outcome, subject) = (evidence.outcome.code(), evidence.subject.clone());
    if let Some(pending) = request_id
        && persist.defer_until_request_row(
            pending,
            "response intercept",
            move |handle, row_id| async move {
                handle
                    .proxy()
                    .insert_response_intercept(
                        session_uuid,
                        Some(row_id),
                        outcome,
                        subject.as_deref(),
                    )
                    .await
                    .map(|_| ())
            },
        )
    {
        return Ok(1);
    }
    let insert = persist.proxy().insert_response_intercept(
        session_uuid,
        request_id,
        evidence.outcome.code(),
        evidence.subject.as_deref(),
    );
    match tokio::time::timeout(WRITE_TIMEOUT, insert).await {
        Ok(Ok(rows)) => Ok(rows),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("write timed out".to_owned()),
    }
}

pub async fn record(state: &AppState, evidence: &InterceptEvidence) -> bool {
    let Some(persist) = state.persist() else {
        return false;
    };
    let Ok(session_uuid) = uuid::Uuid::parse_str(&evidence.session_id) else {
        warn_not_written(evidence, "session id is not a UUID");
        return false;
    };
    match insert_row(persist, session_uuid, evidence).await {
        Ok(1) => true,
        Ok(_) => {
            warn_not_written(evidence, "session row does not exist");
            false
        }
        Err(reason) => {
            warn_not_written(evidence, &reason);
            false
        }
    }
}
