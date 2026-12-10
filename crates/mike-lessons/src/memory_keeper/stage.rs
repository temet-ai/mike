use bytes::Bytes;
use chrono::Utc;
use uuid::Uuid;

use super::block::{Block, KEEPER_MARKER_OPEN};
use super::record::spawn_record;
use super::supply::{Carrier, SupplyRequest, supply_decided};
use crate::held_blocks::InContext;
use crate::injection::Refusal;
use crate::pipeline::{RequestStage, StageBody, StageContext, is_session_own_lane};
use crate::reminders::session_lessons_query::{captured_prompts, recent_user_prompts};
use crate::store::models::{ReminderSource, SystemReminder};
use crate::wire::manifest::AppliedStage;

pub const STAGE: &str = "memory_keeper";
const RECENT_PROMPTS: usize = 4;

pub struct MemoryKeeperStage;

#[async_trait::async_trait]
impl RequestStage for MemoryKeeperStage {
    fn name(&self) -> &'static str {
        STAGE
    }

    fn enabled(&self, ctx: &StageContext<'_>) -> bool {
        ctx.state.in_force.toggles().memory_keeper && is_session_own_lane(ctx) && !ctx.is_tool_loop
    }

    async fn apply(&self, ctx: &StageContext<'_>, body: &mut StageBody) {
        if crate::client_takes::pending_source(
            ctx.session_id,
            crate::wire::system_reminder::Producer::MemoryKeeper.source(),
        ) {
            body.record_unchanged(STAGE, STAGE, "memory_keeper_client_take_pending");
            return;
        }
        let served = crate::client_stages::left_to_client(
            ctx.state,
            ctx.session_id,
            crate::client_stages::MEMORY_KEEPER,
        );
        let held = crate::held_blocks::in_context(
            ctx.session_id,
            crate::wire::system_reminder::Producer::MemoryKeeper.source(),
            body.body(),
            KEEPER_MARKER_OPEN,
        );
        if served || held == InContext::Held || carries_marker(body.body()) {
            body.record_unchanged(STAGE, STAGE, "memory_keeper_served_by_client");
            return;
        }
        if held == InContext::Unknown {
            body.record_unchanged(STAGE, STAGE, "memory_keeper_record_unknown");
            return;
        }
        let Ok(session) = Uuid::parse_str(ctx.session_id) else {
            return;
        };
        let Some(block) = card(ctx, session, body.body()).await else {
            body.record_unchanged(STAGE, STAGE, "memory_keeper_nothing_to_supply");
            return;
        };
        let card = SystemReminder {
            source: ReminderSource::MemoryKeeper,
            payload: block.text.clone(),
        };
        let new_body =
            match crate::injection::append(ctx.session_id, &card, body.body(), ctx.request_id) {
                Ok(new_body) => new_body,
                Err(Refusal::Suppressed(_)) => {
                    body.record_unchanged(STAGE, STAGE, "memory_keeper_card_already_held");
                    return;
                }
                Err(Refusal::NoUserTurn) => {
                    body.record_unchanged(STAGE, STAGE, "memory_keeper_no_user_turn");
                    return;
                }
            };
        let new_bytes = Bytes::from(new_body);
        body.rewrite(
            new_bytes.clone(),
            AppliedStage {
                stage: STAGE,
                policy_id: STAGE,
                policy_version: 1,
                resolved_parameters: serde_json::json!({ "card_hash": block.hash }),
                new_bytes: new_bytes.as_ref(),
                targets: Vec::new(),
                reason_code: "memory_keeper_card_supplied",
                detail: Some(format!(
                    "supplied {} bytes of thread card",
                    block.text.len()
                )),
            },
        );
    }
}

fn carries_marker(body: &[u8]) -> bool {
    let marker = KEEPER_MARKER_OPEN.as_bytes();
    body.windows(marker.len()).any(|window| window == marker)
}

async fn keeper_prompts(ctx: &StageContext<'_>, body: &[u8]) -> Vec<String> {
    let captured = captured_prompts(ctx, RECENT_PROMPTS).await;
    recent_user_prompts(body, &captured, RECENT_PROMPTS).0
}

async fn card(ctx: &StageContext<'_>, session: Uuid, body: &[u8]) -> Option<Block> {
    if !super::deliver::gets_cards(ctx.state.persist(), session) {
        return None;
    }
    let prompts = keeper_prompts(ctx, body).await;
    let (prompt, recent) = prompts.split_first()?;
    let snapshot = ctx.state.keeper_snapshot.load();
    let env = ctx.state.decision_env();
    let outcome = supply_decided(
        env.as_ref(),
        &snapshot,
        &SupplyRequest {
            session,
            project_id: ctx.project_id,
            prompt: Some(prompt),
            cwd: None,
            branch: None,
            recent: recent.iter().map(String::as_str).collect(),
            carrier: Carrier::Proxy,
            now: Utc::now(),
        },
    )
    .await;
    if let Some(record) = outcome.record {
        spawn_record(ctx.state.persist().cloned(), record);
    }
    outcome.block
}

#[cfg(test)]
#[path = "stage_tests.rs"]
mod tests;
