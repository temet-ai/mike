use super::accepted;
use super::context::{EvalInputs, EvalTarget, FleetCtx, ledger_for};
use super::interjection;
use super::steerer_eval::{LlmCallOutcome, rollout::live_before_shadow, run_steerer_loop};
use super::triggers::user_prompt_trigger::{self, Recorded};
use super::triggers::{self, response_trigger};
use crate::config::steerer::SteererConfig;
use crate::llm::OpenRouterClient;
use crate::session_jobs::{self, Actor, TURN_WAIT_SECS};
use crate::state::AppState;
use crate::steerer::gate::strip_harness_scaffold;
use crate::store::models::{Diagnostic, InterceptedRequest};
use crate::store::persistence::scoped_work::inputs::{Completion, Input, Step};
use crate::store::persistence::{PersistError, PersistHandle};
use chrono::{DateTime, Utc};

type ResultJob = Result<Completion, PersistError>;

pub(crate) fn declined(state: &AppState, skip: crate::worker_state::Skip) {
    let actors = [Actor::Intake, Actor::Steer, Actor::Delivery];
    session_jobs::declined(state.persist(), &actors, skip);
}

pub(crate) fn spawn(state: &AppState, config: SteererConfig, llm: OpenRouterClient) {
    for actor in [Actor::Intake, Actor::Steer] {
        let llm = llm.clone();
        let config = config.clone();
        session_jobs::spawn(state, actor, move |state, job| {
            let mut ctx = super::super::fleet_context(&state, config.clone(), llm.clone());
            ctx.config = state.config().steerer.clone();
            async move { process(&ctx, &job, actor).await }
        });
    }
    session_jobs::spawn(state, Actor::Delivery, accepted::send);
}

pub(super) async fn process(ctx: &FleetCtx, job: &Input, actor: Actor) -> ResultJob {
    let (Some(db), Some(request)) = (&ctx.persist, job.request_id) else {
        return Ok(Completion::Skip);
    };
    let target = EvalTarget::from_raw(job.session_uuid.to_string(), request as u64);
    let Some(req) = db.fetch_request_by_id(target.raw_id).await? else {
        return Ok(Completion::Wait("capture_pending", 15));
    };
    if req.session_id != target.session_id || !triggers::is_work_lane(&req.turn_origin) {
        return Ok(Completion::Skip);
    }
    if req
        .completed_at
        .is_none_or(|at| at < Utc::now() - chrono::Duration::hours(24))
    {
        return Ok(Completion::Skip);
    }
    crate::state_store::session_memos()
        .reload_worker_kinds(&target.session_id, crate::state_store::WORKER_READ_BUDGET)
        .await;
    if matches!(actor, Actor::Intake) {
        return intake(ctx, db, job, &target, &req).await;
    }
    if sqlx::query_scalar!(
        "SELECT input_id FROM state.steering_output WHERE request_id=$1 AND event=$2",
        request,
        job.event
    )
    .fetch_optional(db.pool())
    .await?
    .is_some()
    {
        return Ok(Completion::Skip);
    }
    let turn = match job.claim.input_turn_id {
        Some(turn) => Some(turn),
        None => turn_of(db, request).await?,
    };
    if interjection::opened_turn(db, turn).await? {
        return Ok(Completion::Skip);
    }
    accepted::run(
        ctx,
        db,
        job,
        Box::pin(evaluate(ctx, db, job, &target, &req)),
    )
    .await
}

async fn intake(
    ctx: &FleetCtx,
    db: &PersistHandle,
    job: &Input,
    target: &EvalTarget,
    req: &InterceptedRequest,
) -> ResultJob {
    let prompt = strip_harness_scaffold(&req.human_prompt);
    let registry = ctx.steerer_registry.load_full();
    let Some(selection) = triggers::resolve_trigger_steerers(
        ctx,
        &registry,
        job.session_uuid,
        target,
        "request",
        |_| true,
    )
    .await
    else {
        return Ok(Completion::Failure("enrolment_lookup"));
    };
    let recorded = user_prompt_trigger::record_prompt(
        ctx,
        target,
        job.session_uuid,
        job.claim.session_id(),
        &prompt,
    )
    .await?;
    let mut steps = Vec::new();
    let completed = req.completed_at.unwrap_or_else(Utc::now);
    let judged = ctx.config.force_fire
        || job.claim.input_turn_id.is_some()
        || !turn_is_overdue(req.completed_at, Utc::now())
        || turn_of(db, job.source_id).await?.is_some();
    for (n, s) in live_before_shadow(&selection.steerers).iter().enumerate() {
        let mut add = |event, deadline| steps.push((s.uuid.to_string(), event, deadline, n as i64));
        if judged && recorded == Recorded::Prompt && s.trigger_point == "user_prompt" {
            add("user_prompt", completed)
        }
        if judged
            && triggers::response_trigger_gate(&s.trigger_point, req.stop_reason.as_deref(), true)
        {
            add("response", completed);
        }
        if let Some(seconds) = s.params.delivery.quiescence_after_secs {
            let wait = if seconds > 0 {
                seconds
            } else {
                crate::quiescence_worker::quiet_secs_of(&ctx.config)
            };
            add(
                "quiescence",
                completed + chrono::Duration::seconds(wait.min(86400)),
            );
        }
    }
    if let Some(wait) = crate::scoped_work::execution::blocked() {
        return Ok(wait);
    }
    let mut tx = db.pool().begin().await?;
    job.lock(&mut tx).await?;
    for (instance, event, deadline, precedence) in steps {
        job.enqueue(
            &mut tx,
            "fleet_steerer",
            &Step {
                event,
                instance: &instance,
                source_id: job.source_id,
                deadline,
                precedence,
            },
        )
        .await?;
    }
    let done = Completion::Accepted("request", job.source_id);
    job.complete_on(&mut tx, done).await?;
    tx.commit().await?;
    tick_debounce(&registry, &target.session_id);
    Ok(done)
}

async fn evaluate(
    ctx: &FleetCtx,
    db: &PersistHandle,
    job: &Input,
    target: &EvalTarget,
    req: &InterceptedRequest,
) -> ResultJob {
    let registry = ctx.steerer_registry.load_full();
    let Some(selection) = triggers::resolve_trigger_steerers(
        ctx,
        &registry,
        job.session_uuid,
        target,
        &job.event,
        |s| s.uuid.to_string() == job.claim.key.actor.instance,
    )
    .await
    else {
        return Ok(Completion::Failure("enrolment_lookup"));
    };
    let Some(s) = selection.steerers.first() else {
        return Ok(Completion::Skip);
    };
    if job.event == "quiescence" {
        return quiet(ctx, db, job, s.id).await;
    }
    if !ctx.config.force_fire && job.claim.input_turn_id.is_none() {
        let turn = turn_of(db, job.source_id).await?;
        if turn.is_none() {
            return Ok(if turn_is_overdue(req.completed_at, Utc::now()) {
                Completion::Ended("no_turn")
            } else {
                Completion::Wait("awaiting_turn", 30)
            });
        }
    }
    let mut inputs = EvalInputs {
        turn_origin: req.turn_origin.clone(),
        subagent_persona: req.subagent_persona.clone(),
        anchor: triggers::fetch_anchor(ctx, job.session_uuid, target).await,
        evaluation_turn_id: job.claim.input_turn_id,
        ..Default::default()
    };
    if job.event == "user_prompt" {
        if s.trigger_point != "user_prompt" {
            return Ok(Completion::Skip);
        }
        inputs.trigger_point = "user_prompt";
        inputs.eval_text = strip_harness_scaffold(&req.human_prompt);
        inputs.operator_ask = inputs.eval_text.clone();
        inputs.last_user_message = inputs.eval_text.clone();
    } else {
        inputs.trigger_point = "response";
        inputs.eval_text = response_text(db, job.source_id, req).await?;
        if !triggers::response_trigger_gate(
            &s.trigger_point,
            req.stop_reason.as_deref(),
            !inputs.eval_text.is_empty(),
        ) {
            return Ok(Completion::Skip);
        }
        inputs.operator_ask = response_trigger::resolve_operator_ask(
            ctx,
            job.session_uuid,
            &req.human_prompt,
            target,
        )
        .await;
        if crate::wire::machine_text::classify(&inputs.operator_ask).is_some() {
            return Ok(Completion::Skip);
        }
        inputs.last_user_message = strip_harness_scaffold(&req.last_user_message);
        inputs.tool_calls_summary = crate::steerer::verifier::summarise_tool_calls(&req.tool_calls);
        inputs.diagnostics = diagnostics(db, job.source_id).await?;
    }
    let mut outcome = LlmCallOutcome::default();
    run_steerer_loop(
        target,
        &inputs,
        &selection,
        ctx,
        &mut Default::default(),
        &mut outcome,
    )
    .await;
    Ok(outcome_of(outcome.refused, outcome.failed))
}

async fn turn_of(db: &PersistHandle, request: i64) -> Result<Option<i64>, PersistError> {
    Ok(sqlx::query_scalar!(
        "SELECT operator_turn_id FROM requests.requests WHERE id=$1",
        request
    )
    .fetch_optional(db.pool())
    .await?
    .flatten())
}

fn turn_is_overdue(completed_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    completed_at.is_none_or(|at| now - at >= chrono::Duration::seconds(TURN_WAIT_SECS.into()))
}

fn outcome_of(refused: bool, failed: bool) -> Completion {
    if refused {
        Completion::Wait("refused", 60)
    } else if failed {
        Completion::Failure("steering_failed")
    } else {
        Completion::Empty
    }
}

async fn response_text(
    db: &PersistHandle,
    id: i64,
    req: &InterceptedRequest,
) -> Result<String, PersistError> {
    if let Some(text) = db.fetch_accumulated_text_for_request(id).await? {
        return Ok(text);
    }
    let body = req
        .response_body
        .as_ref()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(b).ok());
    Ok(body
        .as_ref()
        .and_then(|v| v["content"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|block| block["text"].as_str())
        .collect())
}

async fn diagnostics(db: &PersistHandle, id: i64) -> Result<Vec<Diagnostic>, PersistError> {
    let rows = sqlx::query!(
        "SELECT category,analyzer,advice,matched_text,match_range,other_hits,created_at
        FROM requests.diagnostics WHERE request_id=$1 ORDER BY id",
        id
    )
    .fetch_all(db.pool())
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            Some(Diagnostic {
                category: serde_json::from_value(serde_json::Value::String(r.category)).ok()?,
                analyzer: r.analyzer,
                advice: r.advice,
                matched_text: r.matched_text,
                match_range: serde_json::from_value(r.match_range.unwrap_or_default())
                    .unwrap_or_default(),
                other_hits: r
                    .other_hits
                    .as_array()
                    .map_or_else(|| r.other_hits.as_u64().unwrap_or(0) as usize, Vec::len),
                created_at: r.created_at,
            })
        })
        .collect())
}

async fn quiet(ctx: &FleetCtx, db: &PersistHandle, job: &Input, id: i64) -> ResultJob {
    let secs = crate::quiescence_worker::quiet_secs_of(&ctx.config);
    let mut targets =
        crate::quiescence_worker::targets::quiescence_targets(&ctx.steerer_registry.load(), secs);
    targets.retain(|t| t.steerer_id == id);
    let Some(row) = db.list_quiescent_turns(&targets, 1).await?.pop() else {
        return Ok(Completion::Skip);
    };
    let text = db
        .fetch_accumulated_text_for_request(job.source_id)
        .await?
        .unwrap_or_default();
    let outcome = super::judge_idle_turn(
        super::JudgeDeps {
            persist: db,
            steerer_registry: &ctx.steerer_registry,
            llm: &ctx.llm,
            key_slot: &ctx.key_slot,
            config: &ctx.config,
            settings: &ctx.settings,
        },
        &row,
        text,
    )
    .await;
    Ok(outcome_of(
        outcome.llm_call_refused,
        outcome.llm_call_failed,
    ))
}

fn tick_debounce(registry: &crate::steerer::registry::SteererRegistry, session: &str) {
    let mut debounce = Default::default();
    for s in &registry.steerers {
        if let Some(ledger) = ledger_for(&mut debounce, session, s.id) {
            ledger.tick();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_without_a_turn_stops_waiting_after_five_minutes() {
        let now = Utc::now();
        let after = |secs| turn_is_overdue(Some(now - chrono::Duration::seconds(secs)), now);
        assert!(!after(299));
        assert!(after(300));
        assert!(turn_is_overdue(None, now));
    }
}

#[cfg(test)]
#[path = "jobs_thread/tests/mod.rs"]
mod thread_tests;
