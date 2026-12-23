use crate::store::persistence::proxy_repo::ProxyPersist as _;
use crate::store::persistence::steerer_repo::SteererPersist as _;
use std::time::Instant;

use axum::response::Response;
use serde_json::Value;

use crate::compose_prompt;
use crate::error::ProxyError;
use crate::state::AppState;
use crate::store::models::{ReminderSource, RequestId, SystemReminder};

use super::attached_reminders::{give_back, give_up_mail};
use super::attribution::stamp_mailbox_source_sent;
use super::{ForwardOutcome, PipelineResult};

pub async fn finalize_and_respond(
    state: AppState,
    handler_start: Instant,
    pipeline: PipelineResult,
    forwarded: ForwardOutcome,
) -> Result<Response, ProxyError> {
    let PipelineResult {
        request_id,
        session_id,
        session_toggles,
        in_flight_guard,
        streaming_model,
        injected_reminders,
        observed_composition_applied,
        composed_system_text,
        carrier_eligible,
        ..
    } = pipeline;
    let ForwardOutcome {
        upstream_resp,
        status,
        resp_headers,
        is_sse_response,
        upstream_url,
        forwarded_headers_for_correction,
        upstream_body_for_correction,
    } = forwarded;

    if !injected_reminders.is_empty() {
        let settled = state.tracker.spawn(settle_reminders(
            state.clone(),
            request_id,
            session_id.clone(),
            status,
            upstream_body_for_correction.clone(),
            injected_reminders.answered(),
        ));
        if let Err(error) = settled.await {
            tracing::warn!(%request_id, %error, "settling the reminders of an answered request failed");
        }
    }

    if carrier_eligible && status.is_success() {
        spawn_push_carrier_stamp(&state, &session_id, request_id, handler_start);
    }

    confirm_composition_alteration(
        &state,
        &session_id,
        observed_composition_applied,
        composed_system_text.as_deref(),
        status,
        upstream_body_for_correction.as_ref(),
    )
    .await;

    let stored_resp_headers: Vec<(String, String)> =
        crate::extract::headers::captured_header_pairs(&resp_headers);

    let upstream_request_id: Option<String> = resp_headers
        .get("request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty())
        .map(String::from);

    super::super::response::forward(super::super::response::ResponseCtx {
        state,
        request_id,
        status,
        stored_resp_headers,
        upstream_request_id,
        session_toggles,
        upstream_resp,
        upstream_url,
        forwarded_headers_for_correction,
        upstream_body_for_correction,
        session_id,
        in_flight_guard,
        handler_start,
        streaming_model,
        resp_headers,
        is_sse_response,
    })
    .await
}

fn spawn_push_carrier_stamp(
    state: &AppState,
    session_id: &str,
    request_id: RequestId,
    handler_start: Instant,
) {
    let Some(persist) = state.persist.clone() else {
        return;
    };
    let Ok(session_uuid) = session_id.parse::<uuid::Uuid>() else {
        return;
    };
    let started_at = chrono::Utc::now()
        - chrono::Duration::from_std(handler_start.elapsed()).unwrap_or_default();
    let db_request_id = request_id.as_u64() as i64;
    if persist.defer_until_request_row(
        db_request_id,
        "push carrier stamp",
        move |handle, row_id| async move {
            handle
                .proxy()
                .stamp_push_carriers(session_uuid, row_id, started_at)
                .await
                .map(|_| ())
        },
    ) {
        return;
    }
    crate::observability::spans::spawn_tracked(&state.tracker, async move {
        if let Err(error) = persist
            .proxy()
            .stamp_push_carriers(session_uuid, db_request_id, started_at)
            .await
        {
            tracing::warn!(%error, session_id = %session_uuid, db_request_id, "failed to stamp the request that carried pushed items");
        }
    });
}

async fn settle_reminders(
    state: AppState,
    request_id: RequestId,
    session_id: String,
    status: reqwest::StatusCode,
    forwarded_bytes: bytes::Bytes,
    reminders: Vec<SystemReminder>,
) {
    let carried = crate::reminders::appender::texts_in_last_user_message(&forwarded_bytes);
    let mut undelivered = Vec::new();
    for reminder in reminders {
        let mail = match &reminder.source {
            ReminderSource::SessionMailbox { message_uuid, .. } => Some(*message_uuid),
            _ => None,
        };
        let reached_the_model =
            status.is_success() && (mail.is_some() || carried.contains(&reminder.payload));
        let not_to_be_tried_again = mail.filter(|_| refused_for_its_content(status));
        if let Some(message_uuid) = not_to_be_tried_again {
            log_mail_given_up(request_id, &session_id, status, &reminder);
            give_up_mail(&state, &session_id, message_uuid).await;
        }
        if reached_the_model || not_to_be_tried_again.is_some() {
            settle_as_sent(&state, request_id, &reminder).await;
        } else {
            log_undelivered_reminder(request_id, &session_id, status, &reminder);
            undelivered.push(reminder);
        }
    }
    give_back(&state, &session_id, undelivered).await;
}

fn log_mail_given_up(
    request_id: RequestId,
    session_id: &str,
    status: reqwest::StatusCode,
    reminder: &SystemReminder,
) {
    tracing::warn!(
        %request_id,
        %session_id,
        status = status.as_u16(),
        source = ?reminder.source,
        "Anthropic refused what the request holds; its mail counts as sent, so that it cannot block the next request"
    );
}

fn refused_for_its_content(status: reqwest::StatusCode) -> bool {
    matches!(
        status,
        reqwest::StatusCode::BAD_REQUEST
            | reqwest::StatusCode::PAYLOAD_TOO_LARGE
            | reqwest::StatusCode::UNPROCESSABLE_ENTITY
    )
}

async fn settle_as_sent(state: &AppState, request_id: RequestId, reminder: &SystemReminder) {
    let Some(persist) = &state.persist else {
        return;
    };
    let db_request_id = request_id.as_u64() as i64;
    if let ReminderSource::SessionMailbox { message_uuid, .. } = &reminder.source {
        stamp_mailbox_source_sent(persist, request_id, db_request_id, *message_uuid).await;
    }
    let ReminderSource::Steerer {
        kind,
        intervention_uuid,
        ..
    } = &reminder.source
    else {
        return;
    };
    let uuid = intervention_uuid.to_string();
    if persist.defer_until_request_row(
        db_request_id,
        "steerer delivery stamp",
        |handle, row_id| async move {
            handle
                .steerer()
                .steering_backfill_delivered_request_id(&uuid, row_id)
                .await
                .map(|_| ())
        },
    ) {
        return;
    }
    let result = persist
        .steerer()
        .steering_backfill_delivered_request_id(intervention_uuid, db_request_id)
        .await;
    log_delivery_confirm_result(request_id, kind, intervention_uuid, result);
}

fn log_delivery_confirm_result(
    request_id: RequestId,
    kind: &str,
    intervention_uuid: &str,
    result: Result<bool, crate::store::persistence::PersistError>,
) {
    match result {
        Ok(true) => log_delivery_confirmed(request_id, kind, intervention_uuid),
        Ok(false) => log_delivery_confirm_no_match(request_id, kind, intervention_uuid),
        Err(e) => log_delivery_confirm_failed(request_id, kind, intervention_uuid, e),
    }
}

fn log_delivery_confirmed(request_id: RequestId, kind: &str, intervention_uuid: &str) {
    tracing::debug!(
        %request_id,
        %intervention_uuid,
        kind = %kind,
        "steering reminder delivery confirmed (payload verified in forwarded body)"
    );
}

fn log_delivery_confirm_no_match(request_id: RequestId, kind: &str, intervention_uuid: &str) {
    tracing::trace!(
        %request_id,
        %intervention_uuid,
        kind = %kind,
        "steering reminder delivery confirm: no matching intervention row"
    );
}

fn log_delivery_confirm_failed(
    request_id: RequestId,
    kind: &str,
    intervention_uuid: &str,
    e: crate::store::persistence::PersistError,
) {
    tracing::warn!(
        %request_id,
        %intervention_uuid,
        kind = %kind,
        error = %e,
        "steering reminder delivery confirm failed"
    );
}

fn log_undelivered_reminder(
    request_id: RequestId,
    session_id: &str,
    status: reqwest::StatusCode,
    reminder: &SystemReminder,
) {
    if status.is_success() {
        log_reminder_claimed_but_absent(request_id, session_id, reminder);
    } else {
        log_reminder_upstream_rejected(request_id, session_id, status, reminder);
    }
}

fn log_reminder_claimed_but_absent(
    request_id: RequestId,
    session_id: &str,
    reminder: &SystemReminder,
) {
    tracing::warn!(
        request_id = %request_id,
        session_id = %session_id,
        source = ?reminder.source,
        "steerer reminder inject reported success but payload absent from forwarded body — requeueing"
    );
}

fn log_reminder_upstream_rejected(
    request_id: RequestId,
    session_id: &str,
    status: reqwest::StatusCode,
    reminder: &SystemReminder,
) {
    tracing::debug!(
        request_id = %request_id,
        session_id = %session_id,
        source = ?reminder.source,
        status = status.as_u16(),
        "steerer reminder delivery unconfirmed (upstream non-2xx) — requeueing"
    );
}

async fn confirm_composition_alteration(
    state: &AppState,
    session_id: &str,
    observed_composition_applied: bool,
    composed_system_text: Option<&str>,
    status: reqwest::StatusCode,
    forwarded_bytes: &[u8],
) {
    if !observed_composition_applied {
        return;
    }
    let Some(expected_text) = composed_system_text else {
        return;
    };
    let forwarded_matches = serde_json::from_slice::<Value>(forwarded_bytes)
        .ok()
        .and_then(|v| compose_prompt::stage::system_block_text(&v, 2))
        .is_some_and(|actual| actual == expected_text);
    if !forwarded_matches || !status.is_success() {
        return;
    }
    let Some(persist) = &state.persist else {
        return;
    };
    if let Err(e) = persist
        .mark_session_prompt_alteration_used(session_id)
        .await
    {
        tracing::warn!(
            session_id = %session_id,
            error = %e,
            "ledger main-row alteration_used stamp failed"
        );
    }
}
