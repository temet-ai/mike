use std::future::Future;
use std::time::Duration;

use serde::Serialize;
use tokio::time::Instant;
use uuid::Uuid;

use crate::api::client_serves::by_deadline;
use crate::api::workspace::roster::RosterEntryDto;
use crate::api::workspace::{Briefing, protocol_text};
use crate::launch::session_tail::session_tail_lines;
use crate::state::AppState;
use crate::store::updater::analysis_completed;

use super::change_record_tail::tail_reminder_text;
use super::formatter::build_reminder_text;
use super::latest_findings;
use super::seat_role::{SeatRole, seat_role};
use super::self_identity::self_identity_text;
use super::workspace_briefing::{briefing_reminder, identity_reminder, render_workspace_briefing};

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ContextBlock {
    pub stage: &'static str,
    pub text: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct KeyedBlock {
    pub stage: &'static str,
    pub text: String,
    pub keys: Vec<crate::client_takes::TakeKey>,
}

impl ContextBlock {
    pub fn keyed(self) -> KeyedBlock {
        let keys = crate::held_blocks::scan::blocks_in(&self.text)
            .iter()
            .map(crate::client_takes::TakeKey::from)
            .collect();
        KeyedBlock {
            stage: self.stage,
            text: self.text,
            keys,
        }
    }
}

const FINDINGS_STAGE: &str = "reminders";
const CONTEXT_BUDGET: Duration = Duration::from_millis(200);
const FINDINGS_READY_BUDGET: Duration = Duration::from_millis(50);

pub const IMPLIED_STAGES: [&str; 4] = [
    crate::client_stages::SELF_IDENTITY,
    crate::client_stages::WORKSPACE_BRIEFING,
    crate::client_stages::CHANGE_RECORD_TAIL,
    crate::client_stages::REMINDERS,
];

pub fn declare_context_client<'a>(
    state: &AppState,
    session_id: &str,
    serves: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    crate::client_stages::declare_from_client(
        state,
        session_id,
        IMPLIED_STAGES.into_iter().chain(serves),
    )
    .unknown
}

pub fn client_text_reached(body: &[u8], text: &str) -> bool {
    let needle = text.as_bytes();
    !needle.is_empty() && body.windows(needle.len()).any(|window| window == needle)
}

struct Gathered {
    role: Option<SeatRole>,
    briefing: Option<(Briefing, Vec<RosterEntryDto>)>,
    tail: Option<Option<Vec<String>>>,
    findings: Option<(u64, String)>,
}

async fn load_held(state: AppState, session_id: String) -> Option<bool> {
    let persist = state.persist()?;
    match persist.load_held_blocks(&session_id).await {
        Ok(found) => Some(found),
        Err(error) => {
            tracing::warn!(session_id, %error, "held blocks: load for /context failed");
            None
        }
    }
}

async fn when<T>(wanted: bool, work: impl Future<Output = Option<T>>) -> Option<T> {
    if wanted { work.await } else { None }
}

async fn gather(
    state: &AppState,
    session: Uuid,
    session_id: &str,
    project_path: &str,
    budget: Duration,
) -> Gathered {
    let deadline = Instant::now() + budget;
    let toggles = state.resolve_session_toggles(session_id);
    let serves = |key| crate::state::client_serves(state, key);
    let wants_briefing = toggles.workspace_briefing && serves("client_serves_workspace_briefing");
    let wants_tail =
        state.in_force.toggles().change_record_tail && serves("client_serves_change_record_tail");
    let wants_findings = toggles.reminders && serves("client_serves_reminders");
    let (state, id, project) = (
        state.clone(),
        session_id.to_owned(),
        project_path.to_owned(),
    );
    let (role_state, role_id) = (state.clone(), id.clone());
    let (briefing_state, briefing_id) = (state.clone(), id.clone());
    let tail_state = state.clone();
    let (held_state, held_id) = (state.clone(), id.clone());
    let (role, briefing, tail, findings, _) = tokio::join!(
        by_deadline(
            deadline,
            async move { seat_role(&role_state, &role_id).await }
        ),
        when(
            wants_briefing,
            by_deadline(deadline, async move {
                render_workspace_briefing(&briefing_state, &briefing_id, &project).await
            }),
        ),
        when(
            wants_tail,
            by_deadline(deadline, async move {
                let persist = tail_state.persist()?;
                Some(session_tail_lines(persist, session).await)
            }),
        ),
        when(
            wants_findings,
            by_deadline(
                deadline,
                async move { latest_findings(&state.store, &id).await }
            ),
        ),
        by_deadline(deadline, load_held(held_state, held_id)),
    );
    Gathered {
        role,
        briefing: briefing.and_then(Result::ok),
        tail: tail.flatten(),
        findings: findings
            .flatten()
            .and_then(|(source, findings)| Some((source, build_reminder_text(&findings)?))),
    }
}

pub async fn prompt_context(
    state: &AppState,
    session: Uuid,
    session_id: &str,
    project_path: &str,
) -> Vec<ContextBlock> {
    prompt_context_within(state, session, session_id, project_path, CONTEXT_BUDGET).await
}

pub async fn prompt_context_within(
    state: &AppState,
    session: Uuid,
    session_id: &str,
    project_path: &str,
    budget: Duration,
) -> Vec<ContextBlock> {
    let gathered = gather(state, session, session_id, project_path, budget).await;
    let toggles = state.resolve_session_toggles(session_id);
    let serves_identity = toggles.self_identity_reminder
        && crate::state::client_serves(state, "client_serves_self_identity");
    let mut blocks = Vec::new();
    if serves_identity && gathered.role != Some(SeatRole::Template) {
        blocks.push(ContextBlock {
            stage: "self_identity",
            text: self_identity_text(session_id),
        });
    }
    if !matches!(gathered.role, Some(SeatRole::Plain | SeatRole::Fork)) {
        return not_held(session_id, blocks);
    }
    if let Some((mut briefing, roster)) = gathered.briefing {
        let roster_text = client_roster_text(state, session_id, &roster);
        if briefing.protocol {
            briefing.roster = roster_text;
        }
        blocks.extend(briefing_blocks(session_id, &briefing));
    }
    if let Some(lines) = gathered.tail {
        blocks.extend(lines.map(|lines| ContextBlock {
            stage: "change_record_tail",
            text: tail_reminder_text(&lines),
        }));
    }
    let source = gathered.findings.as_ref().map(|(source, _)| *source);
    if let Some((_, text)) = gathered.findings {
        blocks.push(ContextBlock {
            stage: FINDINGS_STAGE,
            text,
        });
    }
    let sent = not_held(session_id, blocks);
    if let Some(source) = source
        && sent.iter().any(|block| block.stage == FINDINGS_STAGE)
    {
        super::note_findings_delivered(state, source, None);
    }
    sent
}

fn not_held(session_id: &str, mut blocks: Vec<ContextBlock>) -> Vec<ContextBlock> {
    blocks.retain(|block| crate::held_blocks::holds_text(session_id, &block.text) != Some(true));
    for block in &blocks {
        crate::held_blocks::note_sent(session_id, &block.text);
    }
    blocks
}

fn client_roster_text(state: &AppState, session_id: &str, roster: &[RosterEntryDto]) -> String {
    let held = crate::held_blocks::holds_source(
        session_id,
        crate::wire::system_reminder::Producer::WorkspaceBriefing.source(),
    );
    state
        .workspace_roster_deliveries
        .next_for_client(session_id, held, roster, chrono::Utc::now())
        .update()
        .map(|update| update.text.clone())
        .unwrap_or_default()
}

pub fn briefing_blocks(session_id: &str, briefing: &Briefing) -> Vec<ContextBlock> {
    let mut blocks = Vec::new();
    if briefing.protocol {
        blocks.push(ContextBlock {
            stage: "workspace_protocol",
            text: crate::wire::system_reminder::block(
                crate::wire::system_reminder::Producer::WorkspaceProtocol,
                &protocol_text(briefing.fleet_seat, briefing.tether_mail),
            ),
        });
    }
    blocks.extend(workspace_identity_block(session_id, briefing));
    if !briefing.roster.trim().is_empty() {
        blocks.push(ContextBlock {
            stage: "workspace_briefing",
            text: briefing_reminder(&briefing.roster),
        });
    }
    blocks
}

pub fn workspace_identity_block(session_id: &str, briefing: &Briefing) -> Option<ContextBlock> {
    let mut text = identity_reminder(&briefing.identity);
    if crate::held_blocks::holds_text(session_id, &text) == Some(true) {
        return None;
    }
    if !briefing.summary.trim().is_empty() {
        text.push('\n');
        text.push_str(&identity_reminder(&briefing.summary));
    }
    Some(ContextBlock {
        stage: "workspace_identity",
        text,
    })
}

pub async fn findings_ready_within_budget(state: &AppState, session_id: &str) -> bool {
    let (state, id) = (state.clone(), session_id.to_owned());
    let deadline = Instant::now() + FINDINGS_READY_BUDGET;
    by_deadline(
        deadline,
        async move { findings_ready_for(&state, &id).await },
    )
    .await
    .unwrap_or(false)
}

pub async fn findings_ready_for(state: &AppState, session_id: &str) -> bool {
    let guard = state.store.read().await;
    let mut ids = guard.requests_by_session_id(session_id);
    ids.pop().is_none_or(|id| analysis_completed(&id))
}
