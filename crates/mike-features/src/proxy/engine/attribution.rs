use crate::state::AppState;
use crate::store::models::{ReminderSource, RequestId, SystemReminder};
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::steerer_repo::SteererPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub fn spawn_alter_decision_stamp(
    state: &AppState,
    observed_composition_applied: bool,
    (session_id, request_id): (&str, RequestId),
) {
    if !observed_composition_applied {
        return;
    }
    let Some(persist) = &state.persist else {
        return;
    };
    let session_id_for_alter = session_id.to_string();
    persist.after_request_row(
        request_id,
        Box::new(move |persist_for_alter, _| {
            Box::pin(async move {
                if let Err(e) = persist_for_alter
                    .mark_session_prompt_altered(&session_id_for_alter)
                    .await
                {
                    tracing::warn!(
                        session_id = %session_id_for_alter,
                        error = %e,
                        "ledger main-row altered stamp failed — will retry on the session's next Templated turn"
                    );
                }
            })
        }),
    );
}

pub async fn stamp_steerer_sent(
    state: &AppState,
    request_id: RequestId,
    injected_reminders: &[SystemReminder],
) {
    if injected_reminders.is_empty() {
        return;
    }
    let Some(persist) = &state.persist else {
        return;
    };
    let db_request_id = request_id.as_u64() as i64;
    for reminder in injected_reminders {
        stamp_one_reminder_sent(persist, request_id, db_request_id, reminder).await;
    }
}

async fn stamp_one_reminder_sent(
    persist: &PersistHandle,
    request_id: RequestId,
    db_request_id: i64,
    reminder: &SystemReminder,
) {
    match &reminder.source {
        ReminderSource::Steerer {
            kind,
            intervention_uuid,
            ..
        } => {
            stamp_steerer_source_sent(persist, request_id, db_request_id, kind, intervention_uuid)
                .await;
        }
        ReminderSource::SessionMailbox { message_uuid, .. } => {
            stamp_mailbox_source_sent(persist, request_id, db_request_id, *message_uuid).await;
        }
        ReminderSource::Diagnostic
        | ReminderSource::Lesson
        | ReminderSource::Recall
        | ReminderSource::SelfIdentity
        | ReminderSource::WorkspaceBriefing
        | ReminderSource::MemoryKeeper => {}
    }
}

async fn stamp_steerer_source_sent(
    persist: &PersistHandle,
    request_id: RequestId,
    db_request_id: i64,
    kind: &str,
    intervention_uuid: &str,
) {
    let uuid = intervention_uuid.to_string();
    if persist.defer_until_request_row(
        db_request_id,
        "steerer sent stamp",
        |handle, row_id| async move {
            let steerer = handle.steerer();
            steerer
                .steering_backfill_sent_request_id(&uuid, row_id)
                .await?;
            handle
                .steerer()
                .steering_backfill_trigger_request_id(&uuid, row_id)
                .await
                .map(|_| ())
        },
    ) {
        return;
    }
    let sent = persist
        .steerer()
        .steering_backfill_sent_request_id(intervention_uuid, db_request_id)
        .await;
    log_steerer_sent_stamp_result(request_id, kind, intervention_uuid, sent);

    let trigger = persist
        .steerer()
        .steering_backfill_trigger_request_id(intervention_uuid, db_request_id)
        .await;
    log_steerer_trigger_backfill_result(request_id, kind, intervention_uuid, trigger);
}

fn log_steerer_sent_stamp_result(
    request_id: RequestId,
    kind: &str,
    intervention_uuid: &str,
    result: Result<bool, PersistError>,
) {
    match result {
        Ok(true) => log_steerer_sent_stamped(request_id, kind, intervention_uuid),
        Ok(false) => log_steerer_sent_no_match(request_id, kind, intervention_uuid),
        Err(e) => log_steerer_sent_failed(request_id, kind, intervention_uuid, e),
    }
}

fn log_steerer_sent_stamped(request_id: RequestId, kind: &str, intervention_uuid: &str) {
    tracing::debug!(
        %request_id,
        %intervention_uuid,
        kind = %kind,
        "steering reminder sent_request_id stamped"
    );
}

fn log_steerer_sent_no_match(request_id: RequestId, kind: &str, intervention_uuid: &str) {
    tracing::trace!(
        %request_id,
        %intervention_uuid,
        kind = %kind,
        "steering reminder sent stamp: no matching intervention row"
    );
}

fn log_steerer_sent_failed(
    request_id: RequestId,
    kind: &str,
    intervention_uuid: &str,
    e: PersistError,
) {
    tracing::warn!(
        %request_id,
        %intervention_uuid,
        kind = %kind,
        error = %e,
        "steering reminder sent stamp failed"
    );
}

fn log_steerer_trigger_backfill_result(
    request_id: RequestId,
    kind: &str,
    intervention_uuid: &str,
    result: Result<bool, PersistError>,
) {
    match result {
        Ok(true) => log_steerer_trigger_backfilled(request_id, kind, intervention_uuid),
        Ok(false) => {}
        Err(e) => log_steerer_trigger_backfill_failed(request_id, kind, intervention_uuid, e),
    }
}

fn log_steerer_trigger_backfilled(request_id: RequestId, kind: &str, intervention_uuid: &str) {
    tracing::debug!(
        %request_id,
        %intervention_uuid,
        kind = %kind,
        "same-request steering fire: trigger_request_id backfilled"
    );
}

fn log_steerer_trigger_backfill_failed(
    request_id: RequestId,
    kind: &str,
    intervention_uuid: &str,
    e: PersistError,
) {
    tracing::warn!(
        %request_id,
        %intervention_uuid,
        kind = %kind,
        error = %e,
        "same-request steering fire: trigger_request_id backfill failed"
    );
}

async fn stamp_mailbox_source_sent(
    persist: &PersistHandle,
    request_id: RequestId,
    db_request_id: i64,
    message_uuid: uuid::Uuid,
) {
    if persist.request_row_pending(request_id) {
        let stamped = persist
            .launch()
            .stamp_mailbox_sent_without_request(message_uuid)
            .await;
        let stamped_at = stamped.as_ref().ok().copied().flatten();
        log_mailbox_sent_stamp_result(request_id, message_uuid, stamped.map(|at| at.is_some()));
        persist.defer_until_request_row(
            db_request_id,
            "mailbox sent link",
            move |handle, row_id| async move {
                handle
                    .launch()
                    .link_mailbox_sent_request(message_uuid, row_id, stamped_at)
                    .await
                    .map(|_| ())
            },
        );
        return;
    }
    let result = match persist
        .launch()
        .backfill_mailbox_sent_request_id(message_uuid, db_request_id)
        .await
    {
        Err(first) => {
            tracing::warn!(
                %request_id,
                %message_uuid,
                error = %first,
                "mailbox delivery back-fill failed; stamping the message sent without its request so it is not left claimed"
            );
            persist
                .launch()
                .stamp_mailbox_sent_without_request(message_uuid)
                .await
                .map(|at| at.is_some())
        }
        stamped => stamped,
    };
    log_mailbox_sent_stamp_result(request_id, message_uuid, result);
}

fn log_mailbox_sent_stamp_result(
    request_id: RequestId,
    message_uuid: uuid::Uuid,
    result: Result<bool, PersistError>,
) {
    match result {
        Ok(true) => log_mailbox_sent_backfilled(request_id, message_uuid),
        Ok(false) => log_mailbox_sent_no_match(request_id, message_uuid),
        Err(e) => log_mailbox_sent_failed(request_id, message_uuid, e),
    }
}

fn log_mailbox_sent_backfilled(request_id: RequestId, message_uuid: uuid::Uuid) {
    tracing::debug!(%request_id, %message_uuid, "mailbox delivery back-filled");
}

fn log_mailbox_sent_no_match(request_id: RequestId, message_uuid: uuid::Uuid) {
    tracing::debug!(
        %request_id,
        %message_uuid,
        "mailbox delivery back-fill: no matching undelivered row"
    );
}

fn log_mailbox_sent_failed(request_id: RequestId, message_uuid: uuid::Uuid, e: PersistError) {
    tracing::warn!(
        %request_id,
        %message_uuid,
        error = %e,
        "mailbox delivery back-fill failed"
    );
}
