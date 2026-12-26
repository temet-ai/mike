use crate::store::persistence::eval_repo::EvalPersist as _;
use std::ops::ControlFlow;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::analysis::judge::evidence;
use crate::analysis::judge::input_v2::INPUT_BUILDER_R3;
use crate::analysis::judge::jev::JevVerdict;
use crate::analysis::judge::rubric::{R3, effective_rubric};
use crate::analysis::judge::{
    JudgeFailure, JudgeLabel, JudgeOutcome, JudgeVerdict, build_judge_user_message,
    run_judge_with_usage,
};
use crate::circuit_breaker::CircuitBreaker;
use crate::llm::limiter::Reservation;
use crate::llm::{CallUsage, LlmCallContext, OpenRouterClient};
use crate::session_state::actors::{self, DAY, PEOPLE, Policy};
use crate::store::persistence::turn_verdicts::{
    LegacyStamp, TurnVerdictInsert, VerdictJudgement, VerdictMode, VerdictShape,
};
use crate::store::persistence::{JudgeCandidateRow, PersistHandle};

use super::held_to_receipts;
use super::turn_sweep_log::{
    log_already_stamped, log_below_threshold, log_mark_judge_failed_failed, log_stamp_failed,
    log_stamped, log_sweep_stopped_credential_failure, log_sweep_stopped_refused,
    log_sweep_tripped, log_turn_session_lookup_failed,
};
#[cfg(any(test, feature = "test-seams"))]
use super::turn_sweep_log::{log_sweep_breaker_open, log_sweep_deferred, log_sweep_probing};
use super::v2_judge::verdict_usage;

pub const POLICY: Policy = Policy::new("turn_judge", PEOPLE).within(DAY);

pub struct JudgeSweepParams<'a> {
    pub model_label: &'a str,
    pub system_prompt: &'a str,
    pub rubric_version: &'a str,
    pub batch: i64,
    pub threshold: f32,
    pub backoff_base_secs: i64,
    pub backoff_max_secs: i64,
    pub bundle_id: Option<i64>,
    pub decisions: Option<crate::llm::decisions::point::Decider>,
}

pub struct SweepReport {
    pub labeled: usize,
    pub defer: Option<Duration>,
}

impl SweepReport {
    pub fn labeled(labeled: usize) -> Self {
        Self {
            labeled,
            defer: None,
        }
    }

    pub fn deferred(defer: Duration) -> Self {
        Self {
            labeled: 0,
            defer: Some(defer),
        }
    }
}

pub struct TurnJudgeRuntime {
    pub model: String,
    pub system_prompt: String,
    pub rubric_version: String,
    pub batch_size: i64,
    pub confidence_threshold: f32,
}

pub fn resolve_turn_judge_runtime(
    overlay: &crate::settings::SettingsOverlay,
    cfg: &crate::config::steerer::JudgeConfig,
    fallback_model: &str,
) -> TurnJudgeRuntime {
    let model = overlay
        .judge_worker_model
        .as_deref()
        .filter(|m| !m.is_empty())
        .or(cfg.model.as_deref().filter(|m| !m.is_empty()))
        .unwrap_or(fallback_model)
        .to_owned();
    let model = overlay
        .llm_provider
        .resolve(Some(crate::llm::provider::ModelTier::Standard), &model);

    let system_prompt = overlay
        .judge_worker_system_prompt
        .as_deref()
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| {
            if cfg.system_prompt.trim().is_empty() {
                crate::analysis::judge::judge_system_prompt()
            } else {
                cfg.system_prompt.as_str()
            }
        })
        .to_owned();
    let rubric_version = effective_rubric(&R3, Some(&system_prompt)).id;

    TurnJudgeRuntime {
        model,
        system_prompt,
        rubric_version,
        batch_size: overlay.judge_worker_batch_size.unwrap_or(cfg.batch_size),
        confidence_threshold: overlay
            .judge_worker_confidence_threshold
            .unwrap_or(cfg.confidence_threshold),
    }
}

pub(super) async fn process_legacy(
    state: &crate::state::AppState,
    persist: &PersistHandle,
    llm: &OpenRouterClient,
    cfg: &crate::config::steerer::JudgeConfig,
    turn: i64,
) -> Result<
    crate::store::persistence::scoped_work::inputs::Completion,
    crate::store::persistence::PersistError,
> {
    use crate::store::persistence::scoped_work::inputs::Completion;
    let settings = state.in_force.settings();
    let runtime = resolve_turn_judge_runtime(&settings, cfg, &state.config().steerer.model);
    let Some(client) =
        crate::llm::key::effective_client_for(llm, &state.steerer_openrouter_key, &runtime.model)
    else {
        return Ok(Completion::Wait("client", 60));
    };
    let client = client.with_runtime_settings(crate::settings::resolve_judge_worker_llm_settings(
        &settings,
    ));
    let params = JudgeSweepParams {
        model_label: &runtime.model,
        system_prompt: &runtime.system_prompt,
        rubric_version: &runtime.rubric_version,
        batch: 1,
        threshold: runtime.confidence_threshold,
        backoff_base_secs: cfg.backoff_base_secs,
        backoff_max_secs: cfg.backoff_max_secs,
        bundle_id: settings.bundles.turn_judge,
        decisions: crate::llm::decisions::point::Decider::for_point(
            persist,
            state.in_force.toggles().decisions,
            &settings,
            crate::analysis::judge::jev::POINT,
        ),
    };
    let Some(row) = persist
        .claim_unjudged_turns(1, &runtime.rubric_version)
        .await?
        .pop()
    else {
        return Ok(Completion::Empty);
    };
    let Ok(reservation) = reserve_claim_batch(&client, false, 1) else {
        return Ok(Completion::Wait("budget", 60));
    };
    let Some(attributed) = attribute_turn(persist, &client, &reservation, turn).await else {
        return Ok(Completion::Wait("policy", 300));
    };
    let mut breaker = CircuitBreaker::new(
        cfg.circuit_breaker_threshold,
        Duration::from_secs(cfg.circuit_breaker_cooldown_base_secs),
        Duration::from_secs(cfg.circuit_breaker_cooldown_max_secs),
    );
    Ok(
        match judge_one_turn(persist, &attributed, &mut breaker, &params, &row).await {
            ControlFlow::Continue(true) => Completion::Accepted("verdict", turn),
            _ => Completion::Failure("legacy_judgement"),
        },
    )
}

#[cfg(any(test, feature = "test-seams"))]
pub(super) async fn run_judge_sweep(
    persist: &PersistHandle,
    llm: &OpenRouterClient,
    breaker: &mut CircuitBreaker,
    params: &JudgeSweepParams<'_>,
) -> anyhow::Result<SweepReport> {
    let now = Instant::now();
    if breaker.should_skip(now) {
        log_sweep_breaker_open();
        return Ok(SweepReport::labeled(0));
    }
    let probing = breaker.is_probing(now);
    let reservation = match reserve_claim_batch(llm, probing, params.batch) {
        Ok(reservation) => reservation,
        Err(defer) => {
            log_sweep_deferred(defer);
            return Ok(SweepReport::deferred(defer));
        }
    };

    let candidates = persist
        .claim_unjudged_turns(i64::from(reservation.granted()), params.rubric_version)
        .await
        .map_err(|e| anyhow::anyhow!("claim_unjudged_turns failed: {e}"))?;

    if candidates.is_empty() {
        return Ok(SweepReport::labeled(0));
    }
    if probing {
        log_sweep_probing(candidates[0].turn_id);
    }
    build_dossier_for_claimed(persist, &candidates).await;

    let labeled = judge_candidates(persist, llm, &reservation, breaker, params, &candidates).await;
    Ok(SweepReport::labeled(labeled))
}

#[cfg(any(test, feature = "test-seams"))]
async fn build_dossier_for_claimed(persist: &PersistHandle, candidates: &[JudgeCandidateRow]) {
    let turn_ids: Vec<i64> = candidates.iter().map(|c| c.turn_id).collect();
    if let Err(e) = crate::dossier::worker::build_for_claimed_turns(persist, &turn_ids).await {
        tracing::warn!(error = %e, "judge sweep: dossier backstop build failed");
    }
}

#[cfg(any(test, feature = "test-seams"))]
async fn judge_candidates(
    persist: &PersistHandle,
    llm: &OpenRouterClient,
    reservation: &Reservation,
    breaker: &mut CircuitBreaker,
    params: &JudgeSweepParams<'_>,
    candidates: &[JudgeCandidateRow],
) -> usize {
    let mut labeled = 0usize;
    for c in candidates {
        let Some(turn_llm) = attribute_turn(persist, llm, reservation, c.turn_id).await else {
            continue;
        };
        match judge_one_turn(persist, &turn_llm, breaker, params, c).await {
            ControlFlow::Break(()) => break,
            ControlFlow::Continue(true) => labeled += 1,
            ControlFlow::Continue(false) => {}
        }
    }
    labeled
}

pub fn reserve_claim_batch(
    llm: &OpenRouterClient,
    probing: bool,
    batch: i64,
) -> Result<Reservation, Duration> {
    let desired = if probing { 1 } else { batch.max(1) };
    let budget = llm.budget();
    let sized = desired.min(i64::from(budget.calls_now));
    if sized == 0 {
        return Err(budget.next_slot_in);
    }
    let reservation = llm.reserve(u32::try_from(sized).unwrap_or(u32::MAX));
    if reservation.granted() == 0 {
        return Err(reservation.next_slot_in());
    }
    Ok(reservation)
}

pub async fn attribute_turn(
    persist: &PersistHandle,
    llm: &OpenRouterClient,
    reservation: &Reservation,
    turn_id: i64,
) -> Option<OpenRouterClient> {
    attribute_turn_under(&POLICY, persist, llm, reservation, turn_id).await
}

pub async fn attribute_turn_under(
    policy: &'static Policy,
    persist: &PersistHandle,
    llm: &OpenRouterClient,
    reservation: &Reservation,
    turn_id: i64,
) -> Option<OpenRouterClient> {
    let session_id = match persist.session_id_for_turn(turn_id).await {
        Ok(id) => id,
        Err(e) => {
            log_turn_session_lookup_failed(turn_id, &e);
            None
        }
    };
    if let Some(id) = session_id
        && let Some(skip) = actors::decide_one(persist, policy, id).await.skip()
    {
        log_turn_left_alone(turn_id, id, skip.as_str());
        return None;
    }
    Some(llm.with_reservation(reservation).with_call_context(
        LlmCallContext::for_session(session_id, policy.actor).with_turn(Some(turn_id)),
    ))
}

fn log_turn_left_alone(turn_id: i64, session_id: i64, reason: &str) {
    tracing::debug!(
        turn_id,
        session_id,
        reason,
        "turn judge: session left alone; no judge call"
    );
}

async fn judge_one_turn(
    persist: &PersistHandle,
    llm: &OpenRouterClient,
    breaker: &mut CircuitBreaker,
    params: &JudgeSweepParams<'_>,
    c: &JudgeCandidateRow,
) -> ControlFlow<(), bool> {
    let user_msg = build_judge_user_message(c);
    if let Some(decider) = params.decisions.as_ref()
        && let Some(jev) = super::jev_turn::judge_legacy(
            decider,
            llm,
            c,
            params.system_prompt,
            &user_msg,
            params.threshold,
        )
        .await
    {
        breaker.record(true, Instant::now());
        let judged = LiveJudged {
            turn_id: c.turn_id,
            verdict: &jev.verdict,
            usage: &jev.usage,
            input_text: &user_msg,
            facts: jev.jev.live().facts(),
            made_by: Some(&jev.jev),
        };
        let stored = stamp_and_log(persist, breaker, params, judged).await;
        if stored {
            crate::analysis::judge::jev::mark_stored(decider, &jev.jev, params.threshold).await;
        }
        return ControlFlow::Continue(stored);
    }
    let result = run_judge_with_usage(llm, params.system_prompt, &user_msg, c.turn_id).await;
    let (mut verdict, usage) = match result {
        Ok(v) => {
            breaker.record(true, Instant::now());
            v
        }
        Err(outcome) => {
            return handle_judge_error(persist, breaker, params, c.turn_id, outcome).await;
        }
    };
    let receipts = evidence::receipts_of(persist, c.turn_id, c.tool_call_count).await;
    let facts = held_to_receipts::label(&mut verdict, &receipts);
    let judged = LiveJudged {
        turn_id: c.turn_id,
        verdict: &verdict,
        usage: &usage,
        input_text: &user_msg,
        facts,
        made_by: None,
    };
    ControlFlow::Continue(stamp_and_log(persist, breaker, params, judged).await)
}

async fn handle_judge_error(
    persist: &PersistHandle,
    breaker: &mut CircuitBreaker,
    params: &JudgeSweepParams<'_>,
    turn_id: i64,
    outcome: JudgeOutcome,
) -> ControlFlow<(), bool> {
    match outcome {
        JudgeOutcome::Refused => {
            log_sweep_stopped_refused(turn_id);
            ControlFlow::Break(())
        }
        JudgeOutcome::CredentialFailure => {
            breaker.record(false, Instant::now());
            log_sweep_stopped_credential_failure(turn_id);
            ControlFlow::Break(())
        }
        JudgeOutcome::Failed(failure) => {
            breaker.record(false, Instant::now());
            mark_failed_and_log(persist, params, turn_id, failure).await;
            if breaker.should_skip(Instant::now()) {
                log_sweep_tripped(turn_id);
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(false)
        }
    }
}

async fn mark_failed_and_log(
    persist: &PersistHandle,
    params: &JudgeSweepParams<'_>,
    turn_id: i64,
    failure: JudgeFailure,
) {
    if let Err(e) = persist
        .mark_judge_failed(
            turn_id,
            failure.as_db_code(),
            params.backoff_base_secs,
            params.backoff_max_secs,
        )
        .await
    {
        log_mark_judge_failed_failed(turn_id, &e);
    }
}

fn resolve_outcome_code(verdict: &JudgeVerdict, threshold: f32, turn_id: i64) -> &'static str {
    if verdict.confidence >= threshold {
        return verdict.label.outcome_code();
    }
    log_below_threshold(turn_id, &verdict.label, verdict.confidence, threshold);
    JudgeLabel::Unknown.outcome_code()
}

struct LiveJudged<'a> {
    turn_id: i64,
    verdict: &'a JudgeVerdict,
    usage: &'a CallUsage,
    input_text: &'a str,
    facts: Value,
    made_by: Option<&'a JevVerdict>,
}

async fn stamp_and_log(
    persist: &PersistHandle,
    breaker: &mut CircuitBreaker,
    params: &JudgeSweepParams<'_>,
    judged: LiveJudged<'_>,
) -> bool {
    let turn_id = judged.turn_id;
    let outcome_code = resolve_outcome_code(judged.verdict, params.threshold, turn_id);
    let insert = TurnVerdictInsert {
        turn_id,
        mode: VerdictMode::Live,
        bundle_id: params.bundle_id,
        rubric_version: params.rubric_version,
        input_builder_version: INPUT_BUILDER_R3,
        slices: Vec::new(),
        model: params.model_label,
        judgement: VerdictJudgement {
            shape: VerdictShape::Legacy {
                label: outcome_code,
            },
            confidence: judged.verdict.confidence,
            rationale: &judged.verdict.rationale,
            unmet_ask: &judged.verdict.unmet_ask,
            evidence_quality: judged.verdict.evidence_quality.as_db_code(),
        },
        next_genuine_request_id: None,
        as_of: chrono::Utc::now(),
        input_text: judged.input_text,
        facts: Some(judged.facts),
        attempts: judged.made_by.map(JevVerdict::attempts).unwrap_or_default(),
        usage: verdict_usage(judged.usage),
    };
    match persist
        .eval()
        .insert_live_legacy_verdict_and_stamp(insert, LegacyStamp { outcome_code })
        .await
    {
        Ok((_, true)) => {
            log_stamped(turn_id, outcome_code, judged.verdict.confidence);
            true
        }
        Ok((verdict_id, false)) => {
            log_already_stamped(turn_id, verdict_id);
            false
        }
        Err(e) => {
            breaker.record(false, Instant::now());
            log_stamp_failed(turn_id, &e);
            false
        }
    }
}
