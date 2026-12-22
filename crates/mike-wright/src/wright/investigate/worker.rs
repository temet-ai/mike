use crate::store::persistence::wright_repo::WrightPersist as _;
use std::time::Duration;

use chrono::Utc;

use super::request::{request_for, root_cause_request_for};
use super::{
    EngineerContext, RunMode, RunOutcome, RunRequest, StartRefused, compare, conversation_file,
    reconcile,
};
use crate::base_state::BaseState;
use crate::store::persistence::PersistError;
use crate::store::persistence::wright::Pick;
use crate::worker_state::{Cadence, DueReason, Ran, Refusal, Skip, WorkerRecord, WorkerSpec};

const LEASE_ROLE: &crate::worker_roles::RoleSpec = &crate::worker_roles::WRIGHT_ENGINEER;
const TICK: Duration = Duration::from_secs(60);
pub(crate) const MAX_ATTEMPTS_PER_EPISODE: i64 = 2;
pub const WORKER: WorkerSpec =
    WorkerSpec::new("wright_engineer", Cadence::Every(TICK)).role(LEASE_ROLE);

pub fn spawn_engineer_worker(state: &BaseState) {
    if state.persist().is_none() {
        return log_not_spawned();
    }
    let owned = state.clone();
    state.tracker.spawn(run(owned));
    log_spawned();
}

fn log_not_spawned() {
    tracing::debug!("wright: engineer worker not spawned: no persistence");
}

fn log_spawned() {
    tracing::info!(
        tick_secs = TICK.as_secs(),
        "wright: engineer worker spawned; it idles while the wright toggle is off"
    );
}

async fn run(state: BaseState) {
    let shutdown = state.shutdown();
    let record = crate::worker_state::record(state.persist(), WORKER).await;
    let mut last_unavailable: Option<String> = None;
    let mut reconcile_due = true;
    let mut gate = super::login::Gate { last_renew: None };
    if let Ok(runs) = super::context::runs_dir() {
        conversation_file::delete_left_over(&runs);
    }
    loop {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return,
            () = tokio::time::sleep(TICK) => {}
        }
        let mut pass = Pass {
            last_unavailable: &mut last_unavailable,
            reconcile_due: &mut reconcile_due,
            gate: &mut gate,
            record: &record,
        };
        if !pass_once(&state, &mut pass).await {
            return;
        }
        delete_old_conversations(&state).await;
    }
}

async fn delete_old_conversations(state: &BaseState) {
    if let (Some(persist), Ok(runs)) = (state.persist(), super::context::runs_dir()) {
        conversation_file::delete_expired(persist, persist.host_machine(), &runs).await;
    }
}

pub(crate) struct Pass<'a> {
    pub(crate) last_unavailable: &'a mut Option<String>,
    pub(crate) reconcile_due: &'a mut bool,
    pub(crate) gate: &'a mut super::login::Gate,
    pub(crate) record: &'a WorkerRecord,
}

pub(crate) async fn pass_once(state: &BaseState, pass: &mut Pass<'_>) -> bool {
    if !state.in_force.toggles().wright {
        pass.record.skipped(Skip::ToggleOff);
        return true;
    }
    let Some(persist) = state.persist() else {
        return false;
    };
    let ctx = match EngineerContext::from_state(state).await {
        Ok(ctx) => ctx,
        Err(reason) => {
            note_unavailable(pass.last_unavailable, reason.clone());
            pass.record.refused(Refusal::cannot_serve(reason));
            return true;
        }
    };
    if let Some(reason) = login_refusal(&ctx, pass.gate).await {
        note_unavailable(pass.last_unavailable, reason.clone());
        *pass.reconcile_due = true;
        pass.record.refused(Refusal::cannot_serve(reason));
        return true;
    }
    *pass.last_unavailable = None;
    match persist.worker_role_admission(LEASE_ROLE, TICK).await {
        Ok(()) => recorded_tick(&ctx, pass).await,
        Err(refusal) => {
            *pass.reconcile_due = true;
            pass.record.refused(refusal);
        }
    }
    true
}

async fn recorded_tick(ctx: &EngineerContext, pass: &mut Pass<'_>) {
    pass.record.started();
    let outcome = tick(ctx, pass.reconcile_due).await;
    let ran = Ran::scheduled(outcome.is_none(), DueReason::Scheduled);
    match outcome.as_ref().map(|outcome| &outcome.output) {
        Some(Err(reason)) => pass.record.failed(reason, ran).await,
        Some(Ok(_)) => pass.record.ran(ran).await,
        None if super::limited_until(ctx).await.is_some() => {
            pass.record.skipped(Skip::UsageLimited);
        }
        None => pass.record.ran(ran).await,
    }
}

async fn login_refusal(ctx: &EngineerContext, gate: &mut super::login::Gate) -> Option<String> {
    let horizon = Utc::now() + chrono::Duration::days(1);
    super::login::short_for(&ctx.paths.credentials, horizon)?;
    let wall = match ctx.persist.wright().wright_engineer_limits().await {
        Ok(limits) => i64::from(limits.wall_seconds),
        Err(_) => return None,
    };
    let deadline = Utc::now() + chrono::Duration::seconds(wall);
    gate.refusal(&ctx.paths.binaries.claude, &ctx.paths.credentials, deadline)
        .await
}

fn note_unavailable(last_unavailable: &mut Option<String>, reason: String) {
    if last_unavailable.as_ref() == Some(&reason) {
        return;
    }
    log_unavailable(&reason);
    *last_unavailable = Some(reason);
}

fn log_unavailable(reason: &str) {
    tracing::warn!(error = %reason, "wright: the engineer cannot run on this machine");
}

fn log_outcome(outcome: &RunOutcome) {
    match &outcome.output {
        Ok(_) => log_finding(outcome),
        Err(reason) => log_no_finding(outcome, reason),
    }
}

fn log_finding(outcome: &RunOutcome) {
    if outcome.mode == RunMode::Compare {
        return;
    }
    let out = outcome.out_dir.display().to_string();
    let end = format!("{:?}", outcome.end);
    tracing::info!(
        investigation = outcome.investigation_id,
        finding = outcome.finding_id,
        session_id = %outcome.session_uuid,
        %out,
        %end,
        "wright: engineer run recorded a finding"
    );
}

fn log_no_finding(outcome: &RunOutcome, reason: &str) {
    let out = outcome.out_dir.display().to_string();
    let end = format!("{:?}", outcome.end);
    tracing::warn!(
        investigation = outcome.investigation_id,
        error = %reason,
        session_id = %outcome.session_uuid,
        %out,
        %end,
        "wright: engineer run ended without a finding"
    );
}

fn log_refused(refused: &StartRefused) {
    match refused {
        StartRefused::Launch { .. } | StartRefused::Unavailable(_) => log_refused_warn(refused),
        StartRefused::DailyLimit { .. } | StartRefused::Disabled | StartRefused::Limited { .. } => {
            log_refused_info(refused)
        }
        _ => log_refused_debug(refused),
    }
}

fn log_refused_warn(refused: &StartRefused) {
    tracing::warn!(%refused, "wright: engineer run not started");
}

fn log_refused_info(refused: &StartRefused) {
    tracing::info!(%refused, "wright: engineer run not started");
}

fn log_refused_debug(refused: &StartRefused) {
    tracing::debug!(%refused, "wright: engineer run not started");
}

fn log_reconcile_failed(error: &PersistError) {
    tracing::warn!(error = %error, "wright: engineer runs could not be reconciled");
}

fn log_pick_failed(error: &PersistError) {
    tracing::warn!(error = %error, "wright: the next problem could not be picked");
}

fn log_read_failed(error: &PersistError) {
    tracing::warn!(error = %error, "wright: the picked problem could not be read");
}

async fn next_pick(ctx: &EngineerContext) -> Option<Pick> {
    match ctx
        .persist
        .wright()
        .pick_wright_problem(MAX_ATTEMPTS_PER_EPISODE)
        .await
    {
        Ok(pick) => pick,
        Err(e) => {
            log_pick_failed(&e);
            None
        }
    }
}

async fn read_request(ctx: &EngineerContext, pick: Pick) -> Option<RunRequest> {
    match request_for(&ctx.persist, pick).await {
        Ok(request) => request,
        Err(e) => {
            log_read_failed(&e);
            None
        }
    }
}

async fn next_root_cause(ctx: &EngineerContext) -> Option<RunRequest> {
    let web = ctx.persist.wright();
    let max_attempts = match web.wright_followup_limits().await {
        Ok(limits) => i64::from(limits.max_attempts),
        Err(e) => {
            log_pick_failed(&e);
            return None;
        }
    };
    let pick = match ctx
        .persist
        .wright()
        .pick_wright_root_cause(max_attempts)
        .await
    {
        Ok(pick) => pick?,
        Err(e) => {
            log_pick_failed(&e);
            return None;
        }
    };
    match root_cause_request_for(&ctx.persist, &pick).await {
        Ok(request) => request,
        Err(e) => {
            log_read_failed(&e);
            None
        }
    }
}

pub(crate) async fn tick(ctx: &EngineerContext, reconcile_due: &mut bool) -> Option<RunOutcome> {
    if *reconcile_due {
        match reconcile::settle(&ctx.persist, &ctx.machine).await {
            Ok(settled) => *reconcile_due = settled.kept > 0,
            Err(e) => {
                log_reconcile_failed(&e);
                return None;
            }
        }
    }
    let outcome = pick_and_run(ctx).await;
    *reconcile_due |= outcome.is_some();
    outcome
}

async fn pick_and_run(ctx: &EngineerContext) -> Option<RunOutcome> {
    if repair_waiting(ctx).await || backing_off(ctx).await {
        return None;
    }
    if let Some(request) = next_comparison(ctx).await {
        return run_request(ctx, request).await;
    }
    if let Some(request) = next_root_cause(ctx).await {
        return run_request(ctx, request).await;
    }
    let pick = next_pick(ctx).await?;
    let request = read_request(ctx, pick).await?;
    run_request(ctx, request).await
}

async fn next_comparison(ctx: &EngineerContext) -> Option<RunRequest> {
    match compare::next(&ctx.persist).await {
        Ok(request) => request,
        Err(e) => {
            log_pick_failed(&e);
            None
        }
    }
}

async fn backing_off(ctx: &EngineerContext) -> bool {
    super::limited_until(ctx).await.is_some()
}

async fn repair_waiting(ctx: &EngineerContext) -> bool {
    match ctx.persist.wright().wright_repair_waiting().await {
        Ok(waiting) => waiting,
        Err(e) => {
            log_pick_failed(&e);
            true
        }
    }
}

async fn run_request(ctx: &EngineerContext, request: RunRequest) -> Option<RunOutcome> {
    match super::start_run(ctx, request).await {
        Ok(handle) => {
            let outcome = super::wait(handle).await;
            log_outcome(&outcome);
            Some(outcome)
        }
        Err(refused) => {
            log_refused(&refused);
            None
        }
    }
}
