use crate::store::persistence::lessons_repo::LessonsPersist as _;
#[cfg(test)]
#[path = "actor_tests.rs"]
mod actor_tests;
#[cfg(test)]
mod completion_tests;
mod deferred;
mod evaluation;
pub mod jev;
pub mod prompt;
#[cfg(test)]
mod prompt_settings_tests;
mod rejudge;
#[cfg(test)]
mod rejudge_tests;
#[cfg(test)]
mod retry_tests;
pub mod span_text;
#[cfg(test)]
mod span_text_tests;
#[cfg(test)]
#[path = "state_memos_tests.rs"]
mod state_memos;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod window_tests;

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use tokio::time::{MissedTickBehavior, interval};

use crate::lesson_proposer::ProposerSettings;
use crate::lessons_settings::meta_memory_loop::SUPPLY_VERDICT_PROMPT_KEY;
use crate::llm::decisions::point::Decider;
use crate::llm::{LlmCallContext, LlmError, LlmRole, OpenRouterClient};
use crate::memory_workers::{SUPPLY_VERDICT, Skip};
use crate::session_state::actors::{self, DAY, Inputs, PEOPLE_AND_SEATS, Policy};
use crate::settings::memory_prompts::text_from_rows;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::supplied_items::{PendingSessions, PendingVerdict};
use crate::worker_state::{Cadence, DueReason, Ran, WorkerSpec, find_or_open};
pub use evaluation::Purpose;
use evaluation::{Judged, Write, judge_one};
pub use prompt::SYSTEM as SYSTEM_PROMPT;
use prompt::{Answer, SYSTEM, schema};

pub static POLICY: Policy = Policy::new("supply_verdict", PEOPLE_AND_SEATS).within(DAY);

const LEASE_ROLE: &crate::worker_roles::RoleSpec = &crate::worker_roles::SUPPLY_VERDICT;
const TICK_INTERVAL: Duration = Duration::from_secs(600);

pub const WORKER: WorkerSpec = WorkerSpec::new(SUPPLY_VERDICT, Cadence::Every(TICK_INTERVAL))
    .role(&crate::worker_roles::SUPPLY_VERDICT)
    .seed(seed_from_newest_verdict);

pub fn seed_from_newest_verdict(
    persist: &PersistHandle,
) -> futures::future::BoxFuture<
    '_,
    Result<Option<DateTime<Utc>>, crate::store::persistence::PersistError>,
> {
    Box::pin(crate::store::persistence::judge::newest_supply_verdict_at(
        persist.pool(),
    ))
}
pub const LIVE_BATCH_LIMIT: i64 = 25;
pub const HISTORY_BATCH_LIMIT: i64 = 5;
const LOOKBACK_DAYS: i64 = 14;
const SETTLE_MINUTES: i64 = 30;
const DEFER_HOURS: i64 = 2;
const STANDING_LOOKBACK_DAYS: i64 = 3;
const STANDING_OVERLAP_MINUTES: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    Off,
    NotAdmitted(crate::worker_state::Skip),
    NoClient,
    Ran(Pass),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pass {
    pub judged: usize,
    pub rejudged: usize,
    pub failed: usize,
    pub unresolved: usize,
    pub historical_unresolved: usize,
    pub skipped: usize,
    pub database_failed: bool,
    pub rate_limited: bool,
}

impl Pass {
    pub fn is_empty(&self) -> bool {
        self.judged == 0
            && self.rejudged == 0
            && self.failed == 0
            && self.unresolved == 0
            && self.historical_unresolved == 0
    }

    pub fn counts(&self) -> Value {
        json!({
            "judged": self.judged,
            "rejudged": self.rejudged,
            "failed": self.failed,
            "unresolved": self.unresolved,
            "historical_unresolved": self.historical_unresolved,
            "skipped": self.skipped,
            "database_failed": self.database_failed,
            "rate_limited": self.rate_limited,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JudgeError {
    #[error("{0}")]
    RateLimited(String),
    #[error("{0}")]
    Failed(String),
}

impl From<String> for JudgeError {
    fn from(error: String) -> Self {
        Self::Failed(error)
    }
}

impl From<LlmError> for JudgeError {
    fn from(error: LlmError) -> Self {
        if error.is_refusal() {
            Self::RateLimited(error.to_string())
        } else {
            Self::Failed(error.to_string())
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judgment {
    Label(Answer),
    Unsure,
}

pub trait SupplyJudge {
    fn model(&self) -> &str;
    fn rubric(&self) -> String {
        self.question_set().unwrap_or(self.model()).to_owned()
    }
    fn question_set(&self) -> Option<&str> {
        None
    }
    fn decides_without_model(&self) -> bool {
        false
    }
    fn judge(
        &self,
        item: &PendingVerdict,
        user: &str,
        purpose: Purpose,
    ) -> impl Future<Output = Result<Judgment, JudgeError>> + Send;
}

struct ModelJudge {
    llm: Result<OpenRouterClient, String>,
    model: String,
    system: String,
}

impl SupplyJudge for ModelJudge {
    fn model(&self) -> &str {
        &self.model
    }

    fn rubric(&self) -> String {
        evaluation::fingerprint(&format!("{}\n{}", self.model, self.system))
    }

    async fn judge(
        &self,
        item: &PendingVerdict,
        user: &str,
        purpose: Purpose,
    ) -> Result<Judgment, JudgeError> {
        let client = self
            .llm
            .as_ref()
            .map_err(|reason| JudgeError::RateLimited(reason.clone()))?;
        let llm = client.with_call_context(
            LlmCallContext::for_session(Some(item.session_id), purpose.actor())
                .with_turn(Some(item.turn_id)),
        );
        Ok(Judgment::Label(
            llm.verdict::<Answer>(&self.system, user, schema()).await?,
        ))
    }
}

pub fn spawn_supply_verdict(state: &AppState) {
    let Some(persist) = state.persist().cloned() else {
        tracing::debug!("supply_verdict: no persistence — not spawning");
        return;
    };
    let state = state.clone();
    let shutdown = state.shutdown();
    state.tracker().spawn(async move {
        find_or_open(Some(&persist), WORKER).await;
        let mut ticker = interval(TICK_INTERVAL);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                _ = ticker.tick() => {
                    run_tick(&state, &persist, Utc::now()).await;
                }
            }
        }
    });
}

pub async fn run_tick(state: &AppState, persist: &PersistHandle, now: DateTime<Utc>) -> Tick {
    let tick = gated_tick(state, persist, now).await;
    record(persist, tick, DueReason::Scheduled).await;
    tick
}

pub(super) fn closed_gate(
    judge_lessons: bool,
    admission: Result<(), crate::worker_state::Skip>,
) -> Option<Tick> {
    if !judge_lessons {
        return Some(Tick::Off);
    }
    admission.err().map(Tick::NotAdmitted)
}

async fn gated_tick(state: &AppState, persist: &PersistHandle, now: DateTime<Utc>) -> Tick {
    let judge_lessons = state.in_force.toggles().judge_lessons;
    let decider = state.decision_env().and_then(|env| env.decider(jev::POINT));
    let role = if decider.as_ref().is_some_and(Decider::applies) {
        LEASE_ROLE
    } else {
        &crate::worker_roles::SUPPLY_VERDICT_MODEL
    };
    let admission = if judge_lessons {
        persist.worker_role_admission(role, TICK_INTERVAL).await
    } else {
        Ok(())
    };
    if let Some(skip) = closed_gate(judge_lessons, admission) {
        return skip;
    }
    let settings = ProposerSettings::load(persist).await;
    judge_with_model(state, persist, settings, decider, now).await
}

pub async fn run_now(state: &AppState, persist: &PersistHandle, now: DateTime<Utc>) -> Tick {
    let tick = if state.in_force.toggles().judge_lessons {
        let decider = state.decision_env().and_then(|env| env.decider(jev::POINT));
        let settings = ProposerSettings::load(persist).await;
        judge_with_model(state, persist, settings, decider, now).await
    } else {
        Tick::Off
    };
    record(persist, tick, DueReason::Manual).await;
    tick
}

pub fn skip_of(tick: Tick) -> Result<Pass, Skip> {
    match tick {
        Tick::Ran(pass) => Ok(pass),
        Tick::Off => Err(Skip::Off),
        Tick::NotAdmitted(reason) => Err(Skip::Worker(reason)),
        Tick::NoClient => Err(Skip::NoClient),
    }
}

async fn record(persist: &PersistHandle, tick: Tick, due: DueReason) {
    let record = find_or_open(Some(persist), WORKER).await;
    match skip_of(tick) {
        Ok(pass) => {
            let mut ran = Ran::scheduled(pass.is_empty(), due);
            if due == DueReason::Manual {
                ran.trigger = crate::worker_state::Trigger::Manual;
            }
            record.ran(ran).await;
        }
        Err(reason) => record.skipped(reason.recorded()),
    }
}

async fn judge_with_model(
    state: &AppState,
    persist: &PersistHandle,
    settings: ProposerSettings,
    decider: Option<Decider>,
    now: DateTime<Utc>,
) -> Tick {
    let llm = client(state, &settings.effective_model);
    if llm.is_none() && !decider.as_ref().is_some_and(Decider::applies) {
        return Tick::NoClient;
    };
    let verdict = crate::store::persistence::worker_leases::gate::model_verdict(
        &persist.capabilities().await,
        LEASE_ROLE.name,
        &crate::llm::model_ref::ModelRef::parse(&settings.effective_model),
        now,
    );
    let judge = ModelJudge {
        llm: match verdict {
            crate::machine_state::Verdict::No(reason) => Err(reason),
            _ => llm.ok_or_else(|| "no client for the fallback judge".to_owned()),
        },
        model: settings.effective_model,
        system: system_prompt(persist).await,
    };
    find_or_open(Some(persist), WORKER).await.started();
    match decider {
        Some(decider) => {
            let decided = jev::JevJudge::new(&judge, decider);
            Tick::Ran(judge_batch(persist, &decided, now).await)
        }
        None => Tick::Ran(judge_batch(persist, &judge, now).await),
    }
}

async fn system_prompt(persist: &PersistHandle) -> String {
    let rows = persist.fetch_settings().await.unwrap_or_default();
    prompt_from_rows(&rows)
}

pub fn prompt_from_rows(rows: &[(String, Value)]) -> String {
    text_from_rows(rows, SUPPLY_VERDICT_PROMPT_KEY, SYSTEM)
}

fn client(state: &AppState, model: &str) -> Option<OpenRouterClient> {
    let config = &state.config().steerer;
    let base = OpenRouterClient::new(
        String::new(),
        model.to_owned(),
        Some(config.openrouter_base_url.clone()),
        Some(Duration::from_secs(config.request_timeout_secs)),
    )
    .ok()?
    .with_attribution(LlmRole::JudgeWorker, state.llm_usage_sink.as_ref());
    crate::llm::key::effective_client(&base, &state.steerer_openrouter_key)
}

pub(super) fn standing_window(
    now: DateTime<Utc>,
    covered: Option<DateTime<Utc>>,
) -> (DateTime<Utc>, DateTime<Utc>) {
    let before = now - chrono::Duration::minutes(SETTLE_MINUTES);
    let earliest = now - chrono::Duration::days(STANDING_LOOKBACK_DAYS);
    let from = match covered {
        Some(covered) if covered <= before => {
            (covered - chrono::Duration::minutes(STANDING_OVERLAP_MINUTES)).max(earliest)
        }
        _ => earliest,
    };
    (from, before)
}

async fn attach_standing(persist: &PersistHandle, now: DateTime<Utc>) {
    let covered = deferred::standing_covered().await;
    let (from, before) = standing_window(now, covered);
    match persist
        .lessons()
        .record_standing_lessons(from, before)
        .await
    {
        Ok(_) => deferred::cover_standing(before),
        Err(error) => tracing::warn!(%error, "supply_verdict: standing lessons not matched"),
    }
}

async fn ready_items(
    persist: &PersistHandle,
    judge: &impl SupplyJudge,
    now: DateTime<Utc>,
) -> Result<Vec<PendingVerdict>, crate::store::persistence::PersistError> {
    let sessions =
        PendingSessions::of(POLICY.kinds, now - policy_window()).for_judgment(judge.rubric(), now);
    let items = persist
        .lessons()
        .supplied_items_pending_verdict(
            LIVE_BATCH_LIMIT,
            now - chrono::Duration::days(LOOKBACK_DAYS),
            now - chrono::Duration::minutes(SETTLE_MINUTES),
            &sessions,
        )
        .await?;
    Ok(screened(persist, items).await)
}

fn policy_window() -> chrono::Duration {
    POLICY
        .window
        .and_then(|window| chrono::Duration::from_std(window).ok())
        .unwrap_or(chrono::Duration::days(1))
}

async fn screened(persist: &PersistHandle, items: Vec<PendingVerdict>) -> Vec<PendingVerdict> {
    let sessions: Vec<i64> = items.iter().map(|item| item.session_id).collect();
    let screen = actors::screen(persist, &POLICY, Inputs::with_cap(i64::MAX), &sessions).await;
    items
        .into_iter()
        .filter(|item| screen.acts(item.session_id))
        .collect()
}

pub async fn judge_batch(
    persist: &PersistHandle,
    judge: &impl SupplyJudge,
    now: DateTime<Utc>,
) -> Pass {
    let mut pass = Pass::default();
    attach_standing(persist, now).await;
    let ready = match ready_items(persist, judge, now).await {
        Ok(items) => items,
        Err(error) => {
            tracing::warn!(%error, "supply_verdict: could not list items to judge");
            pass.database_failed = true;
            return pass;
        }
    };
    judge_pending(persist, judge, ready, now, &mut pass).await;
    if !pass.database_failed && (!pass.rate_limited || judge.decides_without_model()) {
        rejudge::rejudge(persist, judge, now, &mut pass).await;
    }
    pass
}

async fn judge_pending(
    persist: &PersistHandle,
    judge: &impl SupplyJudge,
    ready: Vec<PendingVerdict>,
    now: DateTime<Utc>,
    pass: &mut Pass,
) {
    for item in ready {
        match judge_one(persist, judge, &item, Write::New, now).await {
            Ok(Judged::Stored) => pass.judged += 1,
            Ok(Judged::Failed) => pass.failed += 1,
            Ok(Judged::Unsure) => pass.unresolved += 1,
            Ok(Judged::Skipped) => pass.skipped += 1,
            Ok(Judged::RateLimited) => {
                pass.rate_limited = true;
                if !judge.decides_without_model() {
                    break;
                }
            }
            Err(()) => {
                pass.database_failed = true;
                break;
            }
        }
    }
}
