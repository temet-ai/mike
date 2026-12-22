use crate::store::persistence::wright_repo::WrightPersist as _;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use super::engineer::EngineerAnswers;
use super::job::{self, Processed};
use super::steer_apply::Steers;
use super::{Conversation, notice, steering, token};
use crate::base_state::BaseState;
use crate::change_feed::ChangeFeed;
use crate::mike_state::InForce;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistError;
use crate::worker_state::{Cadence, DueReason, Ran, Refusal, Skip, WorkerRecord, WorkerSpec};

const LEASE_ROLE: &crate::worker_roles::RoleSpec = &crate::worker_roles::WRIGHT_CONVERSATION;
pub(crate) const TOGGLE_POLL: Duration = Duration::from_secs(15);
pub(crate) const IDLE_POLL: Duration = Duration::from_secs(5);
const BACKSTOP: Duration = Duration::from_secs(600);
const MIN_WAIT: Duration = Duration::from_secs(1);
const WATCHED: [RowChangedTable; 1] = [RowChangedTable::WrightReplyJobs];
const WAITING_BEAT: Duration = Duration::from_secs(60);
pub const WORKER: WorkerSpec = WorkerSpec::new(
    "wright_conversation",
    Cadence::Event {
        backstop: Some(BACKSTOP),
    },
)
.role(LEASE_ROLE);

static WAKE: LazyLock<Notify> = LazyLock::new(Notify::new);

pub(crate) fn wake() {
    WAKE.notify_one();
}

fn ensure_operator_token() {
    match token::default_path() {
        Ok(path) => write_operator_token(&path),
        Err(reason) => log_no_token_path(&reason),
    }
}

fn write_operator_token(path: &Path) {
    match token::ensure(path) {
        Ok(_) => log_token_ready(path),
        Err(e) => log_token_unwritable(&e, path),
    }
}

fn log_no_token_path(reason: &str) {
    tracing::warn!(reason = %reason, "wright: no operator token written");
}

fn log_token_ready(path: &Path) {
    tracing::info!(path = %path.display(), "wright: operator token ready");
}

fn log_token_unwritable(error: &std::io::Error, path: &Path) {
    tracing::warn!(error = %error, path = %path.display(), "wright: cannot write the operator token");
}

pub fn spawn_conversation_worker(state: &BaseState) {
    ensure_operator_token();
    let Some(persist) = state.persist().cloned() else {
        return tracing::debug!("wright: conversation worker not spawned: no persistence");
    };
    let convo = Conversation {
        steers: Arc::new(Steers {
            persist: persist.clone(),
        }),
        engine: Arc::new(EngineerAnswers::for_state(state)),
        persist,
    };
    let toggles = state.in_force.clone();
    let feed = state.change_feed.clone();
    state
        .tracker
        .spawn(run(convo, feed, toggles, state.shutdown()));
    tracing::info!("wright: conversation worker spawned");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tick {
    pub(crate) steers_applied: usize,
    pub(crate) processed: Processed,
}

pub(crate) async fn tick(convo: &Conversation) -> Result<Tick, PersistError> {
    let mut steers_applied = steering::apply_pending(convo).await?;
    let processed = job::process_next(convo).await?;
    if matches!(processed, Processed::Answered(_)) {
        steers_applied += steering::apply_pending(convo).await?;
    }
    notice::send_due(&convo.persist).await?;
    Ok(Tick {
        steers_applied,
        processed,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Next {
    Now,
    Poll,
    Until(Option<DateTime<Utc>>),
}

async fn pass(convo: &Conversation, record: &WorkerRecord) -> Next {
    if let Err(reason) = convo.engine.available().await {
        record.refused(Refusal::cannot_serve(reason));
        return waiting_elsewhere(convo).await;
    }
    if let Err(refusal) = convo
        .persist
        .worker_role_admission(LEASE_ROLE, IDLE_POLL)
        .await
    {
        record.refused(refusal);
        return waiting_elsewhere(convo).await;
    }
    record.started();
    let ran = |empty| Ran::scheduled(empty, DueReason::Scheduled);
    match tick(convo).await {
        Ok(Tick {
            processed: Processed::Idle,
            steers_applied,
        }) => {
            record.ran(ran(steers_applied == 0)).await;
            match convo.persist.wright().wright_reply_next_due().await {
                Ok(due) => Next::Until(due),
                Err(e) => failed(&e),
            }
        }
        Ok(_) => {
            record.ran(ran(false)).await;
            Next::Now
        }
        Err(e) => {
            record.failed(&e.to_string(), ran(false)).await;
            failed(&e)
        }
    }
}

async fn waiting_elsewhere(convo: &Conversation) -> Next {
    match convo.persist.wright().wright_reply_pending().await {
        Ok(true) => Next::Poll,
        Ok(false) => Next::Until(None),
        Err(e) => failed(&e),
    }
}

fn failed(e: &PersistError) -> Next {
    tracing::warn!(error = %e, "wright: a conversation pass failed");
    Next::Poll
}

pub(crate) fn idle_wait(next: Next, fed: bool, now: DateTime<Utc>) -> Duration {
    let wait = match next {
        Next::Now => return Duration::ZERO,
        Next::Poll => return IDLE_POLL,
        Next::Until(None) => BACKSTOP,
        Next::Until(Some(due)) => (due - now)
            .to_std()
            .unwrap_or(Duration::ZERO)
            .clamp(MIN_WAIT, BACKSTOP),
    };
    if fed { wait } else { wait.min(IDLE_POLL) }
}

pub(crate) async fn step(
    convo: &Conversation,
    toggles: &InForce,
    fed: bool,
    record: &WorkerRecord,
) -> Duration {
    if !toggles.toggles().wright {
        record.skipped(Skip::ToggleOff);
        return TOGGLE_POLL;
    }
    idle_wait(pass(convo, record).await, fed, Utc::now())
}

async fn run(convo: Conversation, feed: ChangeFeed, toggles: InForce, shutdown: CancellationToken) {
    let record = crate::worker_state::record(Some(&convo.persist), WORKER).await;
    loop {
        let since = feed.generation();
        let wait = step(&convo, &toggles, feed.is_fed(), &record).await;
        let woken = Woken {
            feed: &feed,
            since,
            shutdown: &shutdown,
            record: &record,
        };
        if !woken.wait(wait).await {
            return;
        }
    }
}

struct Woken<'a> {
    feed: &'a ChangeFeed,
    since: crate::change_feed::Generation,
    shutdown: &'a CancellationToken,
    record: &'a WorkerRecord,
}

impl Woken<'_> {
    async fn wait(&self, wait: Duration) -> bool {
        let until = tokio::time::Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(tokio::time::Instant::now());
            tokio::select! {
                biased;
                () = self.shutdown.cancelled() => return false,
                () = WAKE.notified() => return true,
                _ = self.feed.wait_for_change(&WATCHED, self.since, left) => return true,
                () = tokio::time::sleep(WAITING_BEAT) => self.record.waiting(),
            }
        }
    }
}
