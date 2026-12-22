pub mod delivery_gate;
pub mod gate_probe;
pub mod gates;
pub mod jev_note;
pub mod judgement;
pub mod log;
pub mod record;
pub mod rollout;
pub mod steps;
#[cfg(test)]
pub mod tests;
pub mod turn_notes;
pub mod verdict_call;

pub use gate_probe::steerer_gate_probe;

use std::collections::HashMap;

use gates::invocation_gate_passed;

use delivery_gate::repeats_last_delivery;
pub use judgement::{Abstention, TurnJudgement};
use log::{log_no_api_key, log_shadow_would_fire, log_unknown_kind};
pub use record::EvaluationScope;
use record::{Recorder, Resolution, resolve_exit, resolve_scope};
use rollout::{is_shadow, live_before_shadow};
use steps::{
    ResolvedVerdict, gate_decline_reason, post_verdict_decline, pre_verdict_decline,
    resolve_verdict_for_steerer,
};

use super::context::{DebounceLedger, EvalInputs, EvalTarget, FleetCtx, SteererSelection};
use super::intervention::{FireContext, record_and_broadcast};
use crate::llm::OpenRouterClient;
use crate::steerer::note_policy::SessionNotes;
use crate::steerer::registry::Steerer;
use crate::steerer::verdict::SteererVerdict;
use crate::store::models::SystemReminder;
#[cfg(test)]
use gates::{pattern_invocation_matches, pattern_matches};
#[cfg(test)]
use verdict_call::resolve_effective_client;

#[derive(Debug, Default, Clone)]
pub struct LlmCallOutcome {
    pub failed: bool,
    pub refused: bool,
    pub last_verdict: Option<SteererVerdict>,
    pub abstention: Option<Abstention>,
}

impl LlmCallOutcome {
    fn abstain(&mut self, reason: Abstention) {
        self.abstention.get_or_insert(reason);
    }
}

pub struct EvalWindow<'a> {
    ctx: &'a FleetCtx,
    target: &'a EvalTarget,
    eval_inputs: &'a EvalInputs,
    selection: &'a SteererSelection<'a>,
    base_llm: &'a OpenRouterClient,
    session_uuid: Option<uuid::Uuid>,
    recorder: Option<Recorder<'a>>,
}

impl EvalWindow<'_> {
    fn scope(&self) -> Option<&EvaluationScope> {
        self.recorder.as_ref().map(|r| &r.scope)
    }
}

pub struct WindowState<'s> {
    debounce: &'s mut HashMap<(String, i64), DebounceLedger>,
    session_notes: Option<SessionNotes>,
    session_block: Option<String>,
    outcome: &'s mut LlmCallOutcome,
}

pub enum StepOutcome {
    Continue,
    StopWindow,
    Fired(uuid::Uuid, SystemReminder),
}

pub struct Exit {
    step: StepOutcome,
    resolution: Box<Resolution>,
}

impl Exit {
    fn not_judged(step: StepOutcome, reason: Abstention) -> Self {
        Self {
            step,
            resolution: Box::new(Resolution::Pass(TurnJudgement::not_judged(reason))),
        }
    }

    fn judged(verdict: SteererVerdict, reason: Abstention) -> Self {
        Self {
            step: StepOutcome::Continue,
            resolution: Box::new(Resolution::Pass(TurnJudgement {
                verdict: Some(verdict),
                abstention: Some(reason),
            })),
        }
    }

    fn would_fire(verdict: SteererVerdict) -> Self {
        Self {
            step: StepOutcome::Continue,
            resolution: Box::new(Resolution::WouldFire(TurnJudgement {
                verdict: Some(verdict),
                abstention: None,
            })),
        }
    }
}

fn kind_supported(steerer: &Steerer) -> bool {
    matches!(steerer.kind.as_str(), "refocus" | "memory_keeper")
}

async fn dispatch_row(window: &EvalWindow<'_>, steerer: &Steerer) -> Option<uuid::Uuid> {
    let recorder = window.recorder.as_ref()?;
    let bundle_id = window.ctx.settings.settings().bundles.steerer(steerer.id);
    recorder.dispatch(steerer, bundle_id).await
}

async fn fire_steerer(
    window: &EvalWindow<'_>,
    steerer: &Steerer,
    resolved: &ResolvedVerdict,
) -> Exit {
    let fire = FireContext {
        ctx: window.ctx,
        steerer,
        effective_model: resolved.effective_llm.model(),
        selection: window.selection,
        verdict: &resolved.verdict,
        target: window.target,
        eval_inputs: window.eval_inputs,
        scope: window.scope(),
    };
    let judgement = TurnJudgement {
        verdict: Some(resolved.verdict.clone()),
        abstention: None,
    };
    match record_and_broadcast(&fire, &resolved.verdict.nudge).await {
        Some((uuid, reminder)) => Exit {
            step: StepOutcome::Fired(uuid, reminder),
            resolution: Box::new(Resolution::Fired {
                intervention: uuid,
                judgement,
            }),
        },
        None => Exit {
            step: StepOutcome::Continue,
            resolution: Box::new(Resolution::Pass(judgement)),
        },
    }
}

async fn judge_past_gate(
    window: &EvalWindow<'_>,
    steerer: &Steerer,
    state: &mut WindowState<'_>,
) -> Exit {
    if let Some(reason) = pre_verdict_decline(window, steerer, state).await {
        state.outcome.abstain(reason);
        return Exit::not_judged(StepOutcome::Continue, reason);
    }
    let resolved = match Box::pin(resolve_verdict_for_steerer(window, steerer, state)).await {
        Ok(resolved) => resolved,
        Err(exit) => return exit,
    };
    let notes = state.session_notes.as_ref();
    if let Some(reason) = post_verdict_decline(window, steerer, &resolved, notes).await {
        state.outcome.abstain(reason);
        return Exit::judged(resolved.verdict, reason);
    }
    let nudge = &resolved.verdict.nudge;
    if repeats_last_delivery(window.ctx, steerer, window.scope(), nudge).await {
        state.outcome.abstain(Abstention::RepeatsLastDelivery);
        return Exit::judged(resolved.verdict, Abstention::RepeatsLastDelivery);
    }
    if is_shadow(steerer) {
        log_shadow_would_fire(window.target, steerer.id);
        return Exit::would_fire(resolved.verdict);
    }
    fire_steerer(window, steerer, &resolved).await
}

async fn evaluate_one_steerer(
    window: &EvalWindow<'_>,
    steerer: &Steerer,
    state: &mut WindowState<'_>,
) -> StepOutcome {
    if window.ctx.shutdown.is_cancelled() {
        state.outcome.abstain(Abstention::ShutDown);
        return StepOutcome::StopWindow;
    }
    if steerer.kind == "turn_notes" {
        turn_notes::after_turn(window, steerer).await;
        return StepOutcome::Continue;
    }
    if !kind_supported(steerer) {
        log_unknown_kind(steerer);
        return StepOutcome::Continue;
    }
    if !invocation_gate_passed(window.ctx, steerer, window.eval_inputs) {
        state.outcome.abstain(gate_decline_reason(steerer));
        return StepOutcome::Continue;
    }
    let row = dispatch_row(window, steerer).await;
    let exit = Box::pin(judge_past_gate(window, steerer, state)).await;
    resolve_exit(window.recorder.as_ref(), row, *exit.resolution).await;
    exit.step
}

async fn build_recorder<'a>(
    ctx: &'a FleetCtx,
    target: &EvalTarget,
    eval_inputs: &EvalInputs,
) -> Option<Recorder<'a>> {
    let persist = ctx.persist.as_ref()?;
    let scope = resolve_scope(ctx, target, eval_inputs).await?;
    Some(Recorder {
        persist,
        scope,
        retain_pass_verdicts: ctx.settings.settings().steerer_retain_pass_verdicts,
    })
}

pub async fn run_steerer_loop(
    target: &EvalTarget,
    eval_inputs: &EvalInputs,
    selection: &SteererSelection<'_>,
    ctx: &FleetCtx,
    debounce: &mut HashMap<(String, i64), DebounceLedger>,
    outcome: &mut LlmCallOutcome,
) -> Option<(uuid::Uuid, SystemReminder)> {
    let session_uuid: Option<uuid::Uuid> = target.session_id.parse().ok();

    let Some(base_llm) = crate::llm::key::effective_client_for_any(
        &ctx.llm,
        &ctx.key_slot,
        selection.steerers.iter().map(|s| s.model.as_str()),
    ) else {
        crate::scoped_work::execution::postpone(
            crate::store::persistence::scoped_work::inputs::Completion::Wait("no_client", 60),
        );
        log_no_api_key(target);
        outcome.abstention = Some(Abstention::NoApiKey);
        return None;
    };

    let window = EvalWindow {
        ctx,
        target,
        eval_inputs,
        selection,
        base_llm: &base_llm,
        session_uuid,
        recorder: build_recorder(ctx, target, eval_inputs).await,
    };
    let mut state = WindowState {
        debounce,
        session_notes: None,
        session_block: None,
        outcome,
    };

    for steerer in live_before_shadow(&selection.steerers) {
        match evaluate_one_steerer(&window, steerer, &mut state).await {
            StepOutcome::Continue => continue,
            StepOutcome::StopWindow => break,
            StepOutcome::Fired(uuid, reminder) => {
                state.outcome.abstention = None;
                return Some((uuid, reminder));
            }
        }
    }
    None
}
