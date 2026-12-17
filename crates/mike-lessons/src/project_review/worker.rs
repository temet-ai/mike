use std::time::{Duration, Instant};

use tokio::time::{MissedTickBehavior, interval};

use super::review::{Desk, ModelReviewer, Outcome};
use crate::lesson_proposer::{ProposerDeps, ProposerSettings};
use crate::quiescence_worker::proposer_tick::{lesson_client, semantic_config};
use crate::scoped_work::Executor;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::project_review::ReviewClaim;
use crate::worker_roles::LESSON_PROPOSER;
use crate::worker_state::{Cadence, DueReason, Ran, Refusal, Skip, WorkerRecord, WorkerSpec};

const TICK_EVERY: Duration = Duration::from_secs(900);

pub const WORKER: WorkerSpec = WorkerSpec::new("project_review", Cadence::Every(TICK_EVERY));

pub fn spawn_project_review(state: &AppState) {
    let Some(persist) = state.persist().cloned() else {
        tracing::debug!("project_review: no persistence; not spawning");
        return;
    };
    let state = state.clone();
    let shutdown = state.shutdown();
    state.tracker().spawn(async move {
        let record = crate::worker_state::record(Some(&persist), WORKER).await;
        let mut ticker = interval(TICK_EVERY);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                () = shutdown.cancelled() => return,
                _ = ticker.tick() => {}
            }
            tokio::select! {
                biased;
                () = shutdown.cancelled() => return,
                () = tick(&state, &persist, &record) => {}
            }
        }
    });
}

async fn admitted(state: &AppState, persist: &PersistHandle) -> Result<Executor, Refusal> {
    if !state.in_force.toggles().judge_lessons {
        return Err(Skip::ToggleOff.into());
    }
    let machine = persist.host_machine().ok_or(Skip::NoHostMachine)?;
    let boot_id = crate::mike_state::current_boot().ok_or(Skip::NoBootId)?;
    if crate::llm::claude::limit::GATE.holding(Instant::now()) {
        return Err(Skip::UsageLimited.into());
    }
    persist.executor_admission(&LESSON_PROPOSER).await?;
    Ok(Executor { machine, boot_id })
}

async fn tick(state: &AppState, persist: &PersistHandle, record: &WorkerRecord) {
    match pass(state, persist, record).await {
        Ok(Pass { reviews, error }) => {
            let ran = Ran::scheduled(reviews == 0, DueReason::Scheduled);
            match error {
                Some(error) => record.failed(&error, ran).await,
                None => record.ran(ran).await,
            }
        }
        Err(refusal) => record.refused(refusal),
    }
}

#[derive(Debug, Default)]
struct Pass {
    reviews: usize,
    error: Option<String>,
}

async fn pass(
    state: &AppState,
    persist: &PersistHandle,
    record: &WorkerRecord,
) -> Result<Pass, Refusal> {
    let executor = admitted(state, persist).await?;
    let settings = ProposerSettings::load(persist).await;
    let llm = lesson_client(
        &state.config().steerer,
        &settings.effective_model,
        state.llm_usage_sink.as_ref(),
        &state.steerer_openrouter_key,
    )
    .ok_or(Skip::NoClient)?;
    record.started();
    let embedding = state.embedding_service();
    let semantic = semantic_config(persist).await;
    let deps = ProposerDeps {
        persist,
        llm: &llm,
        embedding: &embedding,
        semantic: &semantic,
        settings: &settings,
        decisions: None,
    };
    let mut done = Pass::default();
    while done.error.is_none() {
        match persist.lessons().claim_project_review(executor).await {
            Ok(Some(claim)) => {
                if !review(&deps, &claim, &mut done).await {
                    break;
                }
            }
            Ok(None) => break,
            Err(error) => done.error = Some(error.to_string()),
        }
    }
    Ok(done)
}

async fn review(deps: &ProposerDeps<'_>, claim: &ReviewClaim, done: &mut Pass) -> bool {
    let desk = Desk {
        persist: deps.persist,
        embedding: deps.embedding,
        max_chars: deps.settings.max_chars,
    };
    let project_id = claim.work.project_id;
    match desk.review(claim, &ModelReviewer { deps }).await {
        Ok(Outcome::Accepted(accepted)) => {
            done.reviews += 1;
            log_accepted(project_id, &accepted.result);
            true
        }
        Ok(Outcome::NothingToAsk { .. } | Outcome::Dropped) => true,
        Ok(Outcome::Refused(reason)) => {
            log_put_back(project_id, &reason);
            false
        }
        Ok(Outcome::Failed(error)) => {
            log_failed(project_id, &error);
            done.error = Some(error);
            false
        }
        Err(error) => {
            let error = error.to_string();
            log_failed(project_id, &error);
            crate::logged::ok_or_warn(
                claim.work.fail(deps.persist, &error).await,
                "save the project's retry time; its claim expires on its own",
            );
            done.error = Some(error);
            false
        }
    }
}

fn log_accepted(project_id: i64, result: &str) {
    tracing::info!(project_id, result, "project_review: accepted");
}

fn log_put_back(project_id: i64, reason: &str) {
    tracing::info!(
        project_id,
        reason,
        "project_review: put back; no call was possible"
    );
}

fn log_failed(project_id: i64, error: &str) {
    tracing::warn!(
        project_id,
        error,
        "project_review: a review failed and is tried again later"
    );
}
