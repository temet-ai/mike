use super::*;
use crate::api::mail_reply_link::{self, ReplyOrigin};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::proxy_repo::ProxyPersist as _;

mod audit;
mod hold;
mod lanes;
mod legacy_send;
mod read_wait;
mod threaded_send;
mod validation;
mod writer;

pub(crate) use hold::{Hold, Letter};
pub(crate) use lanes::Turn;
pub(crate) use read_wait::reads_after_sends;
pub(crate) use writer::enter_lane;

use audit::record_failed_send;
use validation::validate_send_request;

struct SendContext<'a> {
    to_session_uuid: uuid::Uuid,
    from_session_uuid: Option<uuid::Uuid>,
    message_uuid: uuid::Uuid,
    liveness: Option<crate::workspace::Liveness>,
    body: &'a PostSessionMessageBody,
    progress: &'a writer::Progress,
}

pub(crate) async fn post_session_message(
    State(state): State<AppState>,
    Path(to_session_id): Path<String>,
    Json(body): Json<PostSessionMessageBody>,
) -> Result<Response, Response> {
    let Some(handle) = state.persist() else {
        return Err(mailbox_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "persistence_disabled",
            "session persistence is disabled; the mailbox is not available".to_string(),
        ));
    };

    if let Some(role) = to_session_id.strip_prefix("role:") {
        return post_session_message_role_fanout(&state, handle, role, &body).await;
    }
    if to_session_id.trim() == "fleet" {
        return post_session_message_fanout(&state, handle, FanoutAudience::Fleet, &body).await;
    }

    let to_session_uuid = if let Some(name) = to_session_id.strip_prefix("name:") {
        resolve_name_addressed_recipient(handle, name, &body).await?
    } else if is_fleet_form(&to_session_id) {
        resolve_fleet_addressed_recipient(handle, &to_session_id, &body).await?
    } else {
        resolve_mailbox_recipient(handle, &to_session_id).await?
    };

    let parsed = validate_send_request(handle, to_session_uuid, &body).await?;
    refuse_closed_fleet_seat(handle, parsed.from_session_uuid, to_session_uuid, true).await?;

    let liveness = liveness_for_gate(handle, to_session_uuid).await;
    if state.config().mailbox_reject_send_to_ended_session
        && liveness == Some(crate::workspace::Liveness::Ended)
    {
        record_failed_send(
            handle,
            parsed.from_session_uuid,
            to_session_uuid,
            "recipient_ended",
        )
        .await;
        return Err(mailbox_error(
            StatusCode::CONFLICT,
            "recipient_ended",
            format!(
                "session {to_session_uuid} has ended its workspace registration — it will never turn again to read this message"
            ),
        ));
    }

    writer::accept(
        &state,
        handle,
        writer::Job {
            to_session_uuid,
            message_uuid: uuid::Uuid::new_v4(),
            liveness,
            parsed,
            body,
        },
    )
    .await
}

async fn deliver_send(
    state: &AppState,
    handle: &crate::store::persistence::PersistHandle,
    job: &writer::Job,
    progress: &writer::Progress,
) -> Result<Response, Response> {
    let writer::Job {
        to_session_uuid,
        message_uuid,
        liveness,
        parsed,
        body,
    } = job;
    let (to_session_uuid, liveness) = (*to_session_uuid, *liveness);
    let ctx = SendContext {
        to_session_uuid,
        from_session_uuid: parsed.from_session_uuid,
        message_uuid: *message_uuid,
        liveness,
        body,
        progress,
    };

    let facts = mail_facts(&ctx);
    let reply = unthreaded_reply(parsed, &ctx);
    let sent = if parsed.threading_requested {
        threaded_send::send(
            handle,
            state,
            ctx,
            threaded_send::ThreadingParams {
                thread_id_param: parsed.thread_id_param,
                in_reply_to_param: parsed.in_reply_to_param,
                subject_param: parsed.subject_param.as_deref(),
                raw_thread_id: body.thread_id.as_deref(),
                raw_in_reply_to: body.in_reply_to.as_deref(),
            },
        )
        .await
    } else {
        legacy_send::send(handle, state, ctx).await
    };
    if sent.is_ok() {
        if let Some(reply) = reply {
            spawn_reply_link(state, handle, reply);
        }
        crate::change_record::writers::spawn_mail_event(
            &state.tracker(),
            handle.clone(),
            state.in_force.toggles().change_record,
            facts,
        );
    }
    sent
}

struct UnthreadedReply {
    message: uuid::Uuid,
    from: uuid::Uuid,
    to: uuid::Uuid,
    body: String,
}

fn unthreaded_reply(
    parsed: &validation::ParsedSend,
    ctx: &SendContext<'_>,
) -> Option<UnthreadedReply> {
    if parsed.threading_requested || ctx.body.reply_origin == Some(ReplyOrigin::None) {
        return None;
    }
    Some(UnthreadedReply {
        message: ctx.message_uuid,
        from: parsed.from_session_uuid?,
        to: ctx.to_session_uuid,
        body: ctx.body.message.clone(),
    })
}

fn spawn_reply_link(
    state: &AppState,
    handle: &crate::store::persistence::PersistHandle,
    reply: UnthreadedReply,
) {
    let base = state.base.clone();
    let handle = handle.clone();
    state.tracker().spawn(async move {
        let between = (reply.from, reply.to);
        let Some(parent) =
            mail_reply_link::reply_target_on_send(&base, between, reply.message, &reply.body).await
        else {
            return;
        };
        if let Err(e) = handle
            .launch()
            .attach_reply(reply.message, parent, reply.to, reply.from)
            .await
        {
            tracing::warn!(error = %e, message_uuid = %reply.message, "post_session_message: linking the reply to its parent failed");
        }
    });
}

async fn refuse_closed_fleet_seat(
    handle: &crate::store::persistence::PersistHandle,
    from: Option<uuid::Uuid>,
    to: uuid::Uuid,
    audit: bool,
) -> Result<(), Response> {
    let closed = match handle.fleet().closed_fleet_seat(to).await {
        Ok(closed) => closed,
        Err(e) => {
            tracing::warn!(error = %e, %to, "post_session_message: closed-seat lookup failed");
            return Err(mailbox_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "recipient_state_unavailable",
                "could not verify whether the recipient seat is open; retry the send".to_owned(),
            ));
        }
    };
    let Some(closed) = closed else {
        return Ok(());
    };
    if audit {
        record_failed_send(handle, from, to, "recipient_ended").await;
    }
    Err(mailbox_error(
        StatusCode::CONFLICT,
        "recipient_closed",
        closed.refusal(to),
    ))
}

fn mail_facts(ctx: &SendContext<'_>) -> crate::change_record::writers::MailFacts {
    crate::change_record::writers::MailFacts {
        message_uuid: ctx.message_uuid,
        from: ctx.from_session_uuid,
        to: ctx.to_session_uuid,
        body: ctx.body.message.clone(),
        context: ctx.body.context.clone(),
        at: chrono::Utc::now(),
    }
}

async fn liveness_for_gate(
    handle: &crate::store::persistence::PersistHandle,
    to_session_uuid: uuid::Uuid,
) -> Option<crate::workspace::Liveness> {
    match handle.proxy().fetch_session_liveness(to_session_uuid).await {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!(
                error = %e,
                %to_session_uuid,
                "post_session_message: liveness lookup failed — proceeding without a liveness gate"
            );
            None
        }
    }
}
