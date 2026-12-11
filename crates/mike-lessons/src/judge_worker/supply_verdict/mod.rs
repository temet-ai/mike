use crate::store::persistence::lessons_repo::LessonsPersist as _;
#[cfg(test)]
#[path = "actor_tests.rs"]
mod actor_tests;
mod deferred;
pub mod jev;
pub mod prompt;
#[cfg(test)]
mod prompt_settings_tests;
mod rejudge;
#[cfg(test)]
mod rejudge_tests;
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
use crate::llm::{LlmCallContext, LlmError, LlmRole, OpenRouterClient};
use crate::memory_workers::{SUPPLY_VERDICT, Skip};
use crate::session_state::actors::{self, DAY, Inputs, PEOPLE_AND_SEATS, Policy};
use crate::settings::memory_prompts::text_from_rows;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::supplied_items::{NewVerdict, PendingSessions, PendingVerdict};
use crate::worker_state::{Cadence, DueReason, Ran, WorkerSpec, find_or_open};
pub use prompt::SYSTEM as SYSTEM_PROMPT;
use prompt::{Answer, SYSTEM, schema, user_message, valid};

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
const BATCH: i64 = 25;
const LOOKBACK_DAYS: i64 = 14;
const SETTLE_MINUTES: i64 = 30;
const DEFER_HOURS: i64 = 2;
const STANDING_LOOKBACK_DAYS: i64 = 3;
/// How far back past the last covered window each standing pass re-reads, so a turn whose
/// embeddings land a little after its window passed is still matched.
const STANDING_OVERLAP_MINUTES: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    Off,
    NotLeader,
    NoClient,
    Ran(Pass),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pass {
    pub judged: usize,
    pub rejudged: usize,
    pub failed: usize,
    pub database_failed: bool,
    pub rate_limited: bool,
}

impl Pass {
    pub fn is_empty(&self) -> bool {
        self.judged == 0 && self.rejudged == 0 && self.failed == 0
    }

    pub fn counts(&self) -> Value {
        json!({
            "judged": self.judged,
            "rejudged": self.rejudged,
            "failed": self.failed,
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

pub trait SupplyJudge {
    fn model(&self) -> &str;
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
    ) -> impl Future<Output = Result<Answer, JudgeError>> + Send;
}

struct ModelJudge {
    llm: OpenRouterClient,
    model: String,
    system: String,
}

impl SupplyJudge for ModelJudge {
    fn model(&self) -> &str {
        &self.model
    }

    async fn judge(&self, item: &PendingVerdict, user: &str) -> Result<Answer, JudgeError> {
        let llm = self.llm.with_call_context(
            LlmCallContext::for_session(Some(item.session_id), POLICY.actor)
                .with_turn(Some(item.turn_id)),
        );
        Ok(llm.verdict::<Answer>(&self.system, user, schema()).await?)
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

pub(super) fn closed_gate(judge_lessons: bool, leader: bool) -> Option<Tick> {
    if !judge_lessons {
        return Some(Tick::Off);
    }
    (!leader).then_some(Tick::NotLeader)
}

async fn gated_tick(state: &AppState, persist: &PersistHandle, now: DateTime<Utc>) -> Tick {
    let judge_lessons = state.in_force.toggles().judge_lessons;
    let leader = judge_lessons && persist.holds_worker_role(LEASE_ROLE, TICK_INTERVAL).await;
    if let Some(skip) = closed_gate(judge_lessons, leader) {
        return skip;
    }
    let settings = ProposerSettings::load(persist).await;
    judge_with_model(state, persist, settings, now).await
}

pub async fn run_now(state: &AppState, persist: &PersistHandle, now: DateTime<Utc>) -> Tick {
    let tick = if state.in_force.toggles().judge_lessons {
        let settings = ProposerSettings::load(persist).await;
        judge_with_model(state, persist, settings, now).await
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
        Tick::NotLeader => Err(Skip::NotLeader),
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
    now: DateTime<Utc>,
) -> Tick {
    let Some(llm) = client(state, &settings.effective_model) else {
        return Tick::NoClient;
    };
    let judge = ModelJudge {
        llm,
        model: settings.effective_model,
        system: system_prompt(persist).await,
    };
    find_or_open(Some(persist), WORKER).await.started();
    let env = state.decision_env();
    match jev::JevJudge::new(&judge, env.as_ref()) {
        Some(decided) => Tick::Ran(judge_batch(persist, &decided, now).await),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Write {
    New,
    Replace,
}

enum Judged {
    Stored,
    Failed,
    RateLimited,
}

/// The closed-at window a standing pass reads: only turns closed since the last pass that
/// succeeded (less a short overlap), never more than `STANDING_LOOKBACK_DAYS`. Without a
/// covered bound, or with one that is not behind `now`, it reads the whole lookback.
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
    now: DateTime<Utc>,
) -> Result<Vec<PendingVerdict>, crate::store::persistence::PersistError> {
    let mut reloaded = deferred::Reloaded::default();
    let mut limit = BATCH;
    let sessions = PendingSessions::of(POLICY.kinds, now - policy_window());
    loop {
        let items = persist
            .lessons()
            .supplied_items_pending_verdict(
                limit,
                now - chrono::Duration::days(LOOKBACK_DAYS),
                now - chrono::Duration::minutes(SETTLE_MINUTES),
                &sessions,
            )
            .await?;
        let listed = items.len();
        let ready = deferred::ready(items, &mut reloaded, now, BATCH).await;
        let full = ready.items.len() >= usize::try_from(BATCH).unwrap_or(usize::MAX);
        if limit > BATCH
            || ready.skipped == 0
            || full
            || listed < usize::try_from(limit).unwrap_or(0)
        {
            return Ok(screened(persist, ready.items).await);
        }
        limit =
            BATCH.saturating_add(i64::try_from(ready.skipped.saturating_mul(2)).unwrap_or(BATCH));
    }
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
    let ready = match ready_items(persist, now).await {
        Ok(items) => items,
        Err(error) => {
            tracing::warn!(%error, "supply_verdict: could not list items to judge");
            pass.database_failed = true;
            return pass;
        }
    };
    judge_pending(persist, judge, ready, now, &mut pass).await;
    if !pass.database_failed {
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
        match judge_one(persist, judge, &item, Write::New).await {
            Ok(Judged::Stored) => pass.judged += 1,
            Ok(Judged::Failed) => pass.failed += 1,
            Ok(Judged::RateLimited) => {
                pass.rate_limited = true;
                if !judge.decides_without_model() {
                    break;
                }
                deferred::defer(&item, now);
            }
            Err(()) => {
                pass.database_failed = true;
                break;
            }
        }
    }
}

async fn judge_one(
    persist: &PersistHandle,
    judge: &impl SupplyJudge,
    item: &PendingVerdict,
    write: Write,
) -> Result<Judged, ()> {
    let user = user_message(item);
    let answer = match judge.judge(item, &user).await {
        Err(JudgeError::RateLimited(error)) => return Ok(rate_limited(item.item_id, &error)),
        outcome => checked(item.item_id, outcome),
    };
    let Some(answer) = answer else {
        return Ok(Judged::Failed);
    };
    let stored = store_verdict(persist, judge, item, &user, &answer, write).await?;
    Ok(if stored {
        Judged::Stored
    } else {
        Judged::Failed
    })
}

fn rate_limited(item: i64, error: &str) -> Judged {
    tracing::info!(
        item,
        %error,
        "supply_verdict: no model answered; the item waits for a later pass"
    );
    Judged::RateLimited
}

fn checked(item: i64, outcome: Result<Answer, JudgeError>) -> Option<Answer> {
    match outcome {
        Ok(answer) if valid(&answer) => Some(answer),
        Ok(answer) => warn_unknown_verdict(item, &answer),
        Err(error) => warn_judge_failed(item, &error),
    }
}

fn warn_unknown_verdict(item: i64, answer: &Answer) -> Option<Answer> {
    tracing::warn!(item, verdict = %answer.verdict, "supply_verdict: unknown verdict");
    None
}

fn warn_judge_failed(item: i64, error: &JudgeError) -> Option<Answer> {
    tracing::warn!(item, %error, "supply_verdict: judge call failed");
    None
}

async fn store_verdict(
    persist: &PersistHandle,
    judge: &impl SupplyJudge,
    item: &PendingVerdict,
    user: &str,
    answer: &Answer,
    write: Write,
) -> Result<bool, ()> {
    let verdict = NewVerdict {
        item_id: item.item_id,
        verdict: &answer.verdict,
        rationale: &answer.rationale,
        evidence: &answer.evidence,
        model: judge.model(),
        input_text: user,
        question_set: judge.question_set(),
    };
    let lessons = persist.lessons();
    match write {
        Write::New => lessons.insert_supply_verdict(&verdict).await,
        Write::Replace => lessons.replace_supply_verdict(&verdict).await,
    }
    .map_err(|error| {
        tracing::warn!(item = item.item_id, %error, "supply_verdict: verdict not stored");
    })
}
