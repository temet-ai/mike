pub mod asker;
pub mod author;
pub mod author_again;
pub mod author_asked;
pub mod author_evidence;
pub mod author_features;
pub mod author_git;
pub mod author_history;
pub mod author_jev;
pub mod author_named;
pub mod author_ref;
pub mod author_standing;
pub mod author_text;
pub mod author_trace;
pub mod author_whole;
pub mod checkout;
pub mod git;
pub mod git_calls;
pub mod naming;
pub mod notifications;
pub mod record;
pub mod refs;
pub mod script_writes;
pub mod shell_folders;
pub mod skip;
pub mod supervisor;
pub mod tree;
pub mod waiting;
mod working;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use dashmap::DashMap;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub use git::{Git, GitError};
pub use record::Checkout;
pub use supervisor::spawn_change_record_watcher;
pub use tree::{DeltaKind, FileDelta};

use crate::llm::decisions::point::Decider;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet_repo::FleetPersist as _;

pub type Decide = Arc<dyn Fn() -> Option<Decider> + Send + Sync>;

pub fn ambient() -> Decide {
    Arc::new(|| crate::llm::decisions::ambient::decider(author_jev::POINT))
}

const FEED_CAPACITY: usize = 256;

#[derive(Debug, Clone, Copy)]
pub struct WatchConfig {
    pub notifications: bool,
    pub debounce: Duration,
    pub backstop: Duration,
    pub fallback_poll: Duration,
    pub author_delay: Duration,
    pub edit_window: Duration,
    pub hold_retries: bool,
    pub skip_temporary: bool,
    pub catch_up: Option<chrono::DateTime<chrono::Utc>>,
}

impl Default for WatchConfig {
    fn default() -> Self {
        Self {
            notifications: true,
            debounce: Duration::from_millis(300),
            backstop: Duration::from_secs(600),
            fallback_poll: Duration::from_secs(30),
            author_delay: Duration::from_secs(5),
            edit_window: Duration::from_secs(30),
            hold_retries: false,
            skip_temporary: true,
            catch_up: None,
        }
    }
}

#[derive(Debug, Default)]
pub struct WatchStats {
    pub ready: AtomicBool,
    pub notifications: AtomicBool,
    pub backstop_polls: AtomicU64,
    pub rescans: AtomicU64,
    pub events_recorded: AtomicU64,
    pub authors_named: AtomicU64,
    pub retries_held: AtomicBool,
}

pub struct Running {
    pub stats: Arc<WatchStats>,
    pub token: CancellationToken,
    pub handle: JoinHandle<()>,
}

struct Feed {
    deltas: broadcast::Sender<Vec<FileDelta>>,
    generation: u64,
}

fn next_generation() -> u64 {
    static GENERATION: AtomicU64 = AtomicU64::new(0);
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::AcqRel)
}

fn feeds() -> &'static DashMap<String, Feed> {
    static FEEDS: OnceLock<DashMap<String, Feed>> = OnceLock::new();
    FEEDS.get_or_init(DashMap::new)
}

pub fn key(root: &str) -> String {
    root.trim_end_matches('/').to_string()
}

pub fn subscribe(root: &str) -> Option<broadcast::Receiver<Vec<FileDelta>>> {
    feeds().get(&key(root)).map(|feed| feed.deltas.subscribe())
}

pub fn watched_roots() -> Vec<String> {
    feeds().iter().map(|feed| feed.key().clone()).collect()
}

pub fn is_watching(root: &str) -> bool {
    feeds().contains_key(&key(root))
}

pub fn start(
    persist: PersistHandle,
    checkout: Checkout,
    config: WatchConfig,
    token: CancellationToken,
) -> Running {
    start_with(persist, checkout, config, ambient(), token)
}

pub fn start_with(
    persist: PersistHandle,
    checkout: Checkout,
    config: WatchConfig,
    decide: Decide,
    token: CancellationToken,
) -> Running {
    let stats = Arc::new(WatchStats::default());
    stats
        .retries_held
        .store(config.hold_retries, std::sync::atomic::Ordering::Release);
    let root = key(&checkout.root);
    let (deltas, _) = broadcast::channel(FEED_CAPACITY);
    let generation = next_generation();
    feeds().insert(
        root.clone(),
        Feed {
            deltas: deltas.clone(),
            generation,
        },
    );
    let (names, bursts) = mpsc::unbounded_channel();
    let mut namer = naming::Namer::new(
        persist.clone(),
        &root,
        decide,
        stats.clone(),
        config.author_delay,
        bursts,
    );
    let left = persist.clone();
    let out = checkout::Outputs {
        stats: stats.clone(),
        feed: deltas,
        names,
    };
    let task_token = token.clone();
    let checkout = Checkout {
        root: root.clone(),
        ..checkout
    };
    let handle = tokio::spawn(async move {
        match checkout::Watch::open(persist, checkout, config, out).await {
            Ok(watch) => {
                namer.take_up_unfinished(config.edit_window).await;
                let stopped = task_token.child_token();
                let naming = tokio::spawn(namer.run(stopped.clone()));
                watch.run(task_token).await;
                stopped.cancel();
                if let Err(err) = naming.await {
                    tracing::warn!(%root, error = %err, "change record: the naming task ended badly");
                }
                end_if_gone(&left, &root).await;
            }
            Err(err) => {
                tracing::warn!(%root, error = %err, "change record: the checkout could not be read, so it is not watched");
            }
        }
        feeds().remove_if(&root, |_, feed| feed.generation == generation);
    });
    Running {
        stats,
        token,
        handle,
    }
}

async fn end_if_gone(persist: &PersistHandle, root: &str) {
    if std::path::Path::new(root).is_dir() {
        return;
    }
    let ended = persist
        .fleet()
        .end_naming(root, persist.host_machine())
        .await;
    if let Err(err) = ended {
        tracing::warn!(%root, error = %err, "change record: the changes of a removed checkout still wait for an author");
    }
}
