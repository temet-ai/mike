use bytes::Bytes;

use chrono::Utc;

use crate::api::workspace::roster::RosterEntryDto;
use crate::api::workspace::{
    Briefing, BriefingBuildRequest, RosterDelivery, build_workspace_briefing,
};
use crate::extract::signals::session_place;
use crate::pipeline::{RequestStage, StageBody, StageContext, is_session_own_lane};
use crate::proxy::engine::workspace_register::await_workspace_registration;
use crate::proxy::remote_control::inject::PushDeps;
use crate::state::AppState;
use crate::store::models::{ReminderSource, RequestId};
use crate::wire::manifest::AppliedStage;

use super::stage::{StageManifestCodes, record_outcome_without_body_change};
use super::{PushOrAppendRequest, RemindersOutcome, push_or_append_reminder};

const BRIEFING_SOURCE: &str = crate::wire::system_reminder::Producer::WorkspaceBriefing.source();
const IDENTITY_SOURCE: &str = crate::wire::system_reminder::Producer::WorkspaceIdentity.source();

const WORKSPACE_BRIEFING_CODES: StageManifestCodes = StageManifestCodes {
    stage: "workspace_briefing",
    policy_id: "workspace_briefing",
    delivered_out_of_band: "workspace_briefing_delivered_out_of_band",
    nothing_to_inject: "workspace_briefing_nothing_to_inject",
    source_finding_ids_are_lesson_ids: false,
};

pub struct WorkspaceBriefingRequest<'a> {
    pub state: &'a AppState,
    pub body_bytes: &'a [u8],
    pub session_id: &'a str,
    pub project_path: &'a str,
    pub request_id: RequestId,
    pub push_deps: &'a PushDeps,
}

pub enum WorkspaceBriefingOutcome {
    AlreadyDelivered,
    NoPersist,
    NoProject,
    RegistrationFailed,
    RosterFailed,
    Delivered {
        outcome: RemindersOutcome,
        peer_count: usize,
        delivery: Box<RosterDelivery>,
    },
}

impl WorkspaceBriefingOutcome {
    pub fn early_reason_code(&self) -> Option<&'static str> {
        match self {
            Self::AlreadyDelivered => Some("workspace_briefing_already_delivered"),
            Self::NoPersist => Some("workspace_briefing_no_persist"),
            Self::NoProject => Some("workspace_briefing_no_project"),
            Self::RegistrationFailed => Some("workspace_briefing_registration_failed"),
            Self::RosterFailed => Some("workspace_briefing_roster_failed"),
            Self::Delivered { .. } => None,
        }
    }
}

pub async fn apply_workspace_briefing(
    req: WorkspaceBriefingRequest<'_>,
) -> WorkspaceBriefingOutcome {
    let WorkspaceBriefingRequest {
        state,
        body_bytes,
        session_id,
        project_path,
        request_id,
        push_deps,
    } = req;

    let (mut briefing, roster) =
        match render_workspace_briefing(state, session_id, project_path).await {
            Ok(rendered) => rendered,
            Err(early) => return early,
        };
    let roster_held = crate::held_blocks::holds_source(session_id, BRIEFING_SOURCE).or_else(|| {
        let in_body = [BRIEFING_SOURCE, IDENTITY_SOURCE]
            .iter()
            .any(|source| super::client_context::client_text_reached(body_bytes, source));
        in_body.then_some(true)
    });
    let delivery = state.workspace_roster_deliveries.next_for_proxy(
        session_id,
        roster_held,
        &roster,
        Utc::now(),
    );
    let reminder_text = match &delivery {
        RosterDelivery::Unchanged => return WorkspaceBriefingOutcome::AlreadyDelivered,
        RosterDelivery::Full(update) => {
            if briefing.protocol {
                briefing.roster = update.text.clone();
            }
            briefing_reminder(&briefing.text())
        }
        RosterDelivery::Changes(update) => briefing_reminder(&update.text),
    };
    let outcome = push_or_append_reminder(PushOrAppendRequest {
        push_deps,
        session_id,
        body_bytes,
        source: ReminderSource::WorkspaceBriefing,
        reminder_text,
        source_finding_ids: Vec::new(),
        source_request_id: 0,
        request_id,
    })
    .await;
    WorkspaceBriefingOutcome::Delivered {
        outcome,
        peer_count: roster.iter().filter(|r| !r.is_self).count(),
        delivery: Box::new(delivery),
    }
}

pub async fn render_workspace_briefing(
    state: &AppState,
    session_id: &str,
    project_path: &str,
) -> Result<(Briefing, Vec<RosterEntryDto>), WorkspaceBriefingOutcome> {
    let Some(handle) = state.persist() else {
        return Err(WorkspaceBriefingOutcome::NoPersist);
    };
    if project_path.is_empty() {
        return Err(WorkspaceBriefingOutcome::NoProject);
    }
    let Some(registered) = await_workspace_registration(state, session_id, project_path).await
    else {
        return Err(WorkspaceBriefingOutcome::RegistrationFailed);
    };
    if registered.project_path.is_some()
        && session_place(state, session_id).await.is_none_or(|place| {
            place.project_id != registered.project_id
                || place.location_uuid != registered.location_uuid
        })
    {
        return Err(WorkspaceBriefingOutcome::NoProject);
    }
    let Ok(self_session_uuid) = session_id.parse::<uuid::Uuid>() else {
        return Err(WorkspaceBriefingOutcome::RegistrationFailed);
    };

    let busy_ids = state.in_flight.busy_session_ids();
    let own_path = own_path(handle, &registered).await;
    let build_result = build_workspace_briefing(BriefingBuildRequest {
        handle,
        busy_ids: &busy_ids,
        self_session_uuid,
        project_id: registered.project_id,
        project_path: own_path.as_deref(),
        registered_via: registered.registered_via,
        intent: None,
        cwd: project_path,
    })
    .await;
    let Ok((briefing, roster)) = build_result else {
        return Err(WorkspaceBriefingOutcome::RosterFailed);
    };

    Ok((briefing, roster))
}

pub async fn own_path(
    handle: &crate::store::persistence::PersistHandle,
    registered: &crate::store::persistence::workspace::RegisteredWorkspaceSession,
) -> Option<String> {
    if let Some(root) = registered.root_path.as_deref() {
        return Some(root.to_owned());
    }
    let stored = registered.project_path.as_deref()?;
    Some(
        path_on_machine(
            handle,
            registered.project_id,
            stored,
            Some(registered.machine_uuid),
        )
        .await,
    )
}

pub const NO_LOCATION_ON_THIS_MACHINE: &str =
    "this machine has no registered location for this project";

pub async fn path_on_machine(
    handle: &crate::store::persistence::PersistHandle,
    project_id: i64,
    stored: &str,
    machine: Option<uuid::Uuid>,
) -> String {
    let Some(machine) = machine else {
        return stored.to_owned();
    };
    match handle.machine_location_root(project_id, machine).await {
        Ok(Some(root)) => root,
        Ok(None) => NO_LOCATION_ON_THIS_MACHINE.to_owned(),
        Err(error) => {
            tracing::warn!(%error, project_id, "workspace briefing: could not read this machine's project location; showing the stored path");
            stored.to_owned()
        }
    }
}

pub fn briefing_reminder(text: &str) -> String {
    crate::wire::system_reminder::block(
        crate::wire::system_reminder::Producer::WorkspaceBriefing,
        text.trim_end(),
    )
}

pub fn identity_reminder(text: &str) -> String {
    crate::wire::system_reminder::block(
        crate::wire::system_reminder::Producer::WorkspaceIdentity,
        text.trim_end(),
    )
}

pub struct WorkspaceBriefingStage;

#[async_trait::async_trait]
impl RequestStage for WorkspaceBriefingStage {
    fn name(&self) -> &'static str {
        "workspace_briefing"
    }

    fn enabled(&self, ctx: &StageContext<'_>) -> bool {
        ctx.session_toggles.workspace_briefing && is_session_own_lane(ctx) && !ctx.is_tool_loop
    }

    async fn apply(&self, ctx: &StageContext<'_>, body: &mut StageBody) {
        if crate::client_takes::pending_any_source(
            ctx.session_id,
            &[BRIEFING_SOURCE, IDENTITY_SOURCE],
        ) {
            body.record_unchanged(
                "workspace_briefing",
                "workspace_briefing",
                "workspace_briefing_client_take_pending",
            );
            return;
        }
        if crate::client_stages::left_to_client(
            ctx.state,
            ctx.session_id,
            crate::client_stages::WORKSPACE_BRIEFING,
        ) {
            body.record_unchanged(
                "workspace_briefing",
                "workspace_briefing",
                "workspace_briefing_served_by_client",
            );
            return;
        }
        if ctx
            .state
            .workspace_roster_deliveries
            .state_unknown(ctx.session_id)
        {
            body.record_unchanged(
                "workspace_briefing",
                "workspace_briefing",
                "workspace_briefing_state_unknown",
            );
            return;
        }
        let role = super::seat_role::seat_role(ctx.state, ctx.session_id).await;
        if role == super::seat_role::SeatRole::Template {
            body.record_unchanged(
                "workspace_briefing",
                "workspace_briefing",
                "workspace_briefing_template_session",
            );
            return;
        }
        let push_deps = ctx.state.push_deps();
        let outcome = apply_workspace_briefing(WorkspaceBriefingRequest {
            state: ctx.state,
            body_bytes: body.body(),
            session_id: ctx.session_id,
            project_path: ctx.cwd,
            request_id: ctx.request_id,
            push_deps: &push_deps,
        })
        .await;
        if let Some(reason_code) = outcome.early_reason_code() {
            body.record_unchanged("workspace_briefing", "workspace_briefing", reason_code);
            return;
        }
        let WorkspaceBriefingOutcome::Delivered {
            outcome: appended,
            peer_count,
            delivery,
        } = outcome
        else {
            return;
        };
        let rem_outcome = super::fork_prefix::keep_inherited_prefix(role, body.body(), appended);
        record_roster_delivery(ctx, &rem_outcome, *delivery);
        let RemindersOutcome::Appended {
            body: new_body,
            reminder_text,
            ..
        } = rem_outcome
        else {
            record_outcome_without_body_change(body, &WORKSPACE_BRIEFING_CODES, &rem_outcome);
            return;
        };
        rewrite_with_briefing(ctx, body, Bytes::from(new_body), &reminder_text, peer_count);
    }
}

fn record_roster_delivery(
    ctx: &StageContext<'_>,
    outcome: &RemindersOutcome,
    delivery: RosterDelivery,
) {
    let reached_session = matches!(
        outcome,
        RemindersOutcome::Appended { .. }
            | RemindersOutcome::DeliveredOutOfBand { .. }
            | RemindersOutcome::Suppressed { .. }
    );
    if let (true, RosterDelivery::Full(update) | RosterDelivery::Changes(update)) =
        (reached_session, delivery)
    {
        ctx.state
            .workspace_roster_deliveries
            .record_proxy_delivery(ctx.session_id, update.delivered);
    }
}

fn rewrite_with_briefing(
    ctx: &StageContext<'_>,
    body: &mut StageBody,
    new_bytes: Bytes,
    reminder_text: &str,
    peer_count: usize,
) {
    tracing::debug!(
        request_id = %ctx.request_id,
        session_id = %ctx.session_id,
        peer_count,
        reminder_len = reminder_text.len(),
        "workspace briefing injected <system-reminder> block"
    );
    body.rewrite(
        new_bytes.clone(),
        AppliedStage {
            stage: "workspace_briefing",
            policy_id: "workspace_briefing",
            policy_version: 1,
            resolved_parameters: serde_json::json!({
                "cwd": ctx.cwd,
                "project_id": ctx.project_id,
                "peer_count": peer_count,
            }),
            new_bytes: new_bytes.as_ref(),
            targets: Vec::new(),
            reason_code: "workspace_briefing_injected",
            detail: Some(format!("injected {} bytes", reminder_text.len())),
        },
    );
}

#[cfg(test)]
#[path = "workspace_briefing_db_tests.rs"]
pub mod db_tests;

#[cfg(test)]
#[path = "workspace_briefing_place_db_tests.rs"]
mod place_db_tests;
