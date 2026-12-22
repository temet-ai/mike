#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;

use arc_swap::ArcSwap;
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;
use tracing::warn;

use super::context::{EvalInputs, EvalTarget, FleetCtx, SteererSelection};
use super::steerer_eval::{LlmCallOutcome, run_steerer_loop};
use crate::config::steerer::SteererConfig;
use crate::llm::OpenRouterClient;
use crate::steerer::registry::SteererRegistry;
use crate::steerer::verdict::{SteererVerdict, steerer_verdict_schema};
use crate::store::RequestStore;
use crate::store::models::SystemReminder;
use crate::store::persistence::PersistHandle;

pub struct JudgeDeps<'a> {
    pub persist: &'a PersistHandle,
    pub steerer_registry: &'a ArcSwap<SteererRegistry>,
    pub llm: &'a OpenRouterClient,
    pub key_slot: &'a crate::llm::key::OpenRouterKeySlot,
    pub config: &'a SteererConfig,
    pub settings: &'a crate::mike_state::InForce,
}

pub struct JudgeTurnCloseNowOutcome {
    pub fired: Option<(uuid::Uuid, SystemReminder)>,
    pub llm_call_failed: bool,
    pub llm_call_refused: bool,
}

pub fn turn_close_fleet_ctx(deps: &JudgeDeps<'_>) -> FleetCtx {
    FleetCtx {
        event_tx: tokio::sync::broadcast::channel(1).0,
        store: Arc::new(RwLock::new(RequestStore::new(
            crate::store::retention::RetentionPolicy::default(),
        ))),
        persist: Some(deps.persist.clone()),
        steerer_registry: Arc::new(ArcSwap::from_pointee(SteererRegistry::default())),
        llm: deps.llm.clone(),
        key_slot: deps.key_slot.clone(),
        toggles: crate::mike_state::InForce::default(),
        config: deps.config.clone(),
        shutdown: CancellationToken::new(),
        remote_control_streams: crate::proxy::remote_control::ReplyStreams::default(),
        injection_gate: Arc::new(crate::injection::InjectionGate),
        settings: deps.settings.clone(),
    }
}

pub async fn run_turn_close_window(
    ctx: &FleetCtx,
    target: &EvalTarget,
    eval_inputs: &EvalInputs,
    selection: &SteererSelection<'_>,
) -> JudgeTurnCloseNowOutcome {
    let mut throwaway_debounce = HashMap::new();
    let mut llm_outcome = LlmCallOutcome::default();
    let fired = run_steerer_loop(
        target,
        eval_inputs,
        selection,
        ctx,
        &mut throwaway_debounce,
        &mut llm_outcome,
    )
    .await;
    JudgeTurnCloseNowOutcome {
        fired,
        llm_call_failed: llm_outcome.failed,
        llm_call_refused: llm_outcome.refused,
    }
}

pub fn apply_evidence_gate(verdict: &mut SteererVerdict) {
    if verdict.checklist.is_empty() {
        return;
    }
    let mut evidenced_not_done = false;
    for item in &mut verdict.checklist {
        if item.evidence.trim().is_empty() {
            item.status = "not_run".to_string();
        } else if item.status == "not_done" {
            evidenced_not_done = true;
        }
    }
    if !evidenced_not_done {
        verdict.fires = false;
    }
}

pub async fn confirm_quorum(
    llm: &OpenRouterClient,
    system: &str,
    user_msg: &str,
) -> (usize, usize) {
    let schema = steerer_verdict_schema();
    let (r2, r3) = tokio::join!(
        llm.verdict::<SteererVerdict>(system, user_msg, schema.clone()),
        llm.verdict::<SteererVerdict>(system, user_msg, schema),
    );
    let mut votes_fire = 1usize;
    let mut votes_total = 1usize;
    for r in [r2, r3] {
        match r {
            Ok(mut v) => {
                apply_evidence_gate(&mut v);
                votes_total += 1;
                if v.fires {
                    votes_fire += 1;
                }
            }
            Err(e) => {
                warn!(
                    error = %e,
                    "steerer fleet: quorum confirmation call failed — counted as no-fire"
                );
            }
        }
    }
    (votes_fire, votes_total)
}

fn render_diagnostics(inputs: &EvalInputs) -> String {
    inputs
        .diagnostics
        .iter()
        .map(|d| {
            format!(
                "[{}] {} — matched: {:?}",
                d.category.as_str(),
                d.advice,
                d.matched_text
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn build_judge_user_message(inputs: &EvalInputs) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(8);

    if !inputs.operator_ask.is_empty() {
        parts.push(format!("User ask:\n{}", inputs.operator_ask));
    }
    if !inputs.last_user_message.is_empty() && inputs.last_user_message != inputs.operator_ask {
        parts.push(format!("Latest message:\n{}", inputs.last_user_message));
    }
    match inputs.turn_origin.as_str() {
        "subagent" => {
            let persona = inputs
                .subagent_persona
                .as_deref()
                .unwrap_or("unknown specialist");
            parts.push(format!("Acting agent: subagent · {persona}"));
        }
        "primary" | "primary_first" => {
            parts.push("Acting agent: main orchestrator (not a specialist subagent)".to_string());
        }
        _ => {}
    }
    if !inputs.tool_calls_summary.is_empty() {
        parts.push(format!(
            "Tool calls this turn:\n{}",
            inputs.tool_calls_summary
        ));
    }
    let label = if inputs.trigger_point == "user_prompt" {
        "User prompt to evaluate:"
    } else {
        "Assistant response to evaluate:"
    };
    if !inputs.eval_text.is_empty() {
        parts.push(format!("{label}\n{}", inputs.eval_text));
    }
    if let Some(anchor) = &inputs.anchor {
        parts.push(format!(
            "Session context:\nState of play: {}\nNext: {}",
            anchor.state_of_play, anchor.next
        ));
    }
    if !inputs.diagnostics.is_empty() {
        parts.push(format!(
            "Analysis findings:\n{}",
            render_diagnostics(inputs)
        ));
    }
    parts.join("\n\n")
}
