pub mod appender;
pub mod change_record_tail;
pub mod client_context;
pub mod code_findings;
pub mod fork_prefix;
pub mod formatter;
pub mod git_read_hint;
pub mod inject;
pub mod lesson_injection_backfill;
pub mod seat_role;
pub mod self_identity;
pub mod stage;
pub mod workspace_briefing;

#[cfg(test)]
pub mod appender_tests;
#[cfg(test)]
pub mod client_context_findings_tests;
#[cfg(test)]
pub mod client_context_tests;
#[cfg(test)]
mod client_take_tests;
#[cfg(test)]
pub mod fork_prefix_tests;
#[cfg(test)]
pub mod git_read_hint_tests;
#[cfg(test)]
mod identity_once_tests;
#[cfg(test)]
pub mod reminders_stage_tests;
#[cfg(test)]
pub mod self_identity_stage_tests;
#[cfg(any(test, feature = "test-seams"))]
pub mod stage_test_support;
#[cfg(any(test, feature = "test-seams"))]
pub mod test_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub mod workspace_briefing_stage_tests;

pub use crate::features_settings::RemindersConfig;
pub use self_identity::{SelfIdentityRequest, apply_self_identity};

use crate::injection::Refusal;
use crate::store::RequestStore;
use crate::store::models::{ReminderSource, RequestId, SystemReminder};
use crate::store::persistence::steerer_repo::SteererPersist as _;

#[derive(Debug)]
pub enum RemindersOutcome {
    Unchanged,
    Unspliceable,
    Appended {
        body: Vec<u8>,
        reminder_text: String,
        source_finding_ids: Vec<i64>,
        source_request_id: u64,
    },
    DeliveredOutOfBand {
        reminder_text: String,
        source_finding_ids: Vec<i64>,
        source_request_id: u64,
    },
    Suppressed {
        reason: &'static str,
    },
}

pub struct PushOrAppendRequest<'a> {
    pub push_deps: &'a crate::proxy::remote_control::inject::PushDeps,
    pub session_id: &'a str,
    pub body_bytes: &'a [u8],
    pub source: ReminderSource,
    pub reminder_text: String,
    pub source_finding_ids: Vec<i64>,
    pub source_request_id: u64,
    pub request_id: RequestId,
}

pub async fn push_or_append_reminder(req: PushOrAppendRequest<'_>) -> RemindersOutcome {
    let PushOrAppendRequest {
        push_deps,
        session_id,
        body_bytes,
        source,
        reminder_text,
        source_finding_ids,
        source_request_id,
        request_id,
    } = req;
    let probe = SystemReminder {
        source: source.clone(),
        payload: reminder_text.clone(),
    };
    let admission = push_deps
        .gate
        .admit_for_request(session_id, &probe, body_bytes);
    if let Some(reason) = admission.suppression_reason() {
        tracing::debug!(
            session_id,
            reason,
            source = ?probe.source,
            payload_len = probe.payload.len(),
            "injection gate suppressed a reminder this session has already received"
        );
        return RemindersOutcome::Suppressed { reason };
    }
    if admission.may_wake()
        && let Ok(recipient) = session_id.parse::<uuid::Uuid>()
        && crate::proxy::remote_control::inject::try_push_reminder(push_deps, recipient, &probe)
            .await
    {
        return RemindersOutcome::DeliveredOutOfBand {
            reminder_text,
            source_finding_ids,
            source_request_id,
        };
    }
    try_append_reminder(
        AppendTarget {
            session_id,
            body_bytes,
            request_id,
        },
        source,
        reminder_text,
        source_finding_ids,
        source_request_id,
    )
}

#[derive(Debug, Clone, Copy)]
pub struct AppendTarget<'a> {
    pub session_id: &'a str,
    pub body_bytes: &'a [u8],
    pub request_id: RequestId,
}

fn try_append_reminder(
    target: AppendTarget<'_>,
    source: ReminderSource,
    reminder_text: String,
    source_finding_ids: Vec<i64>,
    source_request_id: u64,
) -> RemindersOutcome {
    let reminder = SystemReminder {
        source,
        payload: reminder_text,
    };
    match crate::injection::append(
        target.session_id,
        &reminder,
        target.body_bytes,
        target.request_id,
    ) {
        Ok(body) => RemindersOutcome::Appended {
            body,
            reminder_text: reminder.payload,
            source_finding_ids,
            source_request_id,
        },
        Err(Refusal::Suppressed(reason)) => RemindersOutcome::Suppressed { reason },
        Err(Refusal::NoUserTurn) => RemindersOutcome::Unchanged,
        Err(Refusal::Unspliceable) => RemindersOutcome::Unspliceable,
    }
}

pub async fn latest_findings(
    store: &tokio::sync::RwLock<RequestStore>,
    session_id: &str,
) -> Option<(u64, Vec<crate::store::models::Diagnostic>)> {
    let guard = store.read().await;
    if let Some((request_id, findings)) = guard.latest_findings(session_id) {
        return Some((request_id.as_u64(), findings));
    }
    let prev_id = guard.requests_by_session_id(session_id).pop()?;
    let entry = guard.get(&prev_id)?;
    if entry.diagnostics.is_empty() {
        return None;
    }
    Some((prev_id.as_u64(), entry.diagnostics.clone()))
}

pub fn note_findings_delivered(
    state: &crate::state::AppState,
    source_request_id: u64,
    delivered_request_id: Option<RequestId>,
) {
    let (Some(persist), Ok(source)) = (state.persist().cloned(), i64::try_from(source_request_id))
    else {
        return;
    };
    let delivered = delivered_request_id.and_then(|id| i64::try_from(id.as_u64()).ok());
    crate::observability::spans::spawn_tracked(&state.tracker, async move {
        if let Err(error) = persist
            .steerer()
            .mark_findings_delivered(source, delivered)
            .await
        {
            tracing::warn!(%error, source, "a delivered finding could not be marked");
        }
        let receipt = delivered.map_or_else(
            || format!("client_context:{source}"),
            |request| format!("request:{request}"),
        );
        let arrived = crate::llm::decisions::trace::Delivery {
            consumer: crate::analysis::phrase_point::CONSUMER,
            destination: crate::analysis::phrase_point::destination(source),
            receipt: Some(receipt),
            at: chrono::Utc::now(),
            failure: None,
        };
        if let Err(error) = crate::llm::decisions::trace::confirm(&persist, &[arrived]).await {
            tracing::warn!(%error, source, "a delivered finding could not be confirmed");
        }
    });
}

pub async fn apply_reminders(
    body_bytes: &[u8],
    session_id: &str,
    store: &tokio::sync::RwLock<RequestStore>,
    cfg: &RemindersConfig,
    request_id: RequestId,
    push_deps: &crate::proxy::remote_control::inject::PushDeps,
) -> RemindersOutcome {
    if !cfg.enabled {
        return RemindersOutcome::Unchanged;
    }

    let Some((source_request_id, findings)) = latest_findings(store, session_id).await else {
        return RemindersOutcome::Unchanged;
    };

    let reminder_text = match formatter::build_reminder_text(&findings) {
        Some(text) => text,
        None => return RemindersOutcome::Unchanged,
    };

    let source_finding_ids: Vec<i64> = findings.iter().map(|d| d.match_range.0 as i64).collect();
    push_or_append_reminder(PushOrAppendRequest {
        push_deps,
        session_id,
        body_bytes,
        source: ReminderSource::Diagnostic,
        reminder_text,
        source_finding_ids,
        source_request_id,
        request_id,
    })
    .await
}
