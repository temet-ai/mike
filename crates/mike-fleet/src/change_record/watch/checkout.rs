use crate::store::persistence::fleet_repo::FleetPersist as _;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, Utc};
use tokio::sync::{broadcast, mpsc};
use tokio::time::{Instant, MissedTickBehavior};
use tokio_util::sync::CancellationToken;

use super::author_ref;
use super::git::{Git, GitError};
use super::notifications::{Notifier, Places, QUEUE, Signal};
use super::record::{self, Burst as Changes, Checkout, Moment, Source, Windows};
use super::refs::RefState;
use super::tree::{FileDelta, KnownTree};
use super::{WatchConfig, WatchStats};
use crate::change_record::placed::Placed;
use crate::store::persistence::PersistHandle;

pub struct Watch {
    persist: PersistHandle,
    git: Git,
    checkout: Checkout,
    config: WatchConfig,
    stats: Arc<WatchStats>,
    feed: broadcast::Sender<Vec<FileDelta>>,
    names: mpsc::UnboundedSender<Changes>,
    tree: KnownTree,
    refs: RefState,
    notifier: Option<Notifier>,
    rx: mpsc::Receiver<Signal>,
    overflow: Arc<AtomicBool>,
    last_full: Instant,
}

const MIN_RESCAN: std::time::Duration = std::time::Duration::from_secs(60);
const TEARDOWN_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

pub async fn torn_down(root: &str, deltas: &[FileDelta], wait: std::time::Duration) -> bool {
    if !deltas
        .iter()
        .any(|d| d.change == super::tree::DeltaKind::Deleted)
    {
        return false;
    }
    let present = || std::path::Path::new(root).join(".git").exists();
    if !present() {
        return true;
    }
    tokio::time::sleep(wait).await;
    !present()
}

pub struct Outputs {
    pub stats: Arc<WatchStats>,
    pub feed: broadcast::Sender<Vec<FileDelta>>,
    pub names: mpsc::UnboundedSender<Changes>,
}

struct Burst {
    at: DateTime<Utc>,
    paths: BTreeSet<String>,
    refs: bool,
    rescan: bool,
}

impl Watch {
    pub async fn open(
        persist: PersistHandle,
        checkout: Checkout,
        config: WatchConfig,
        out: Outputs,
    ) -> Result<Self, GitError> {
        let Outputs { stats, feed, names } = out;
        let git = Git::new(checkout.root.clone());
        let tree = KnownTree::baseline(&git).await?;
        let refs = RefState::baseline(&git).await?;
        let (git_dir, common_dir) = git.git_dirs().await?;
        let places = Places {
            root: checkout.root.clone().into(),
            git_dir,
            common_dir,
        };
        let (tx, rx) = mpsc::channel(QUEUE);
        let overflow = Arc::new(AtomicBool::new(false));
        let notifier = if config.notifications {
            start_notifier(&places, &tree, tx, overflow.clone())
        } else {
            None
        };
        stats
            .notifications
            .store(notifier.is_some(), Ordering::Release);
        Ok(Self {
            persist,
            git,
            checkout,
            config,
            stats,
            feed,
            names,
            tree,
            refs,
            notifier,
            rx,
            overflow,
            last_full: Instant::now(),
        })
    }

    pub async fn run(mut self, token: CancellationToken) {
        let every = if self.notifier.is_some() {
            self.config.backstop
        } else {
            self.config.fallback_poll
        };
        let mut backstop = tokio::time::interval_at(Instant::now() + every, every);
        backstop.set_missed_tick_behavior(MissedTickBehavior::Delay);
        self.catch_up().await;
        self.stats.ready.store(true, Ordering::Release);
        loop {
            tokio::select! {
                () = token.cancelled() => break,
                signal = self.rx.recv(), if self.notifier.is_some() => match signal {
                    Some(first) => {
                        if !self.on_burst(first).await {
                            break;
                        }
                    }
                    None => self.notifier = None,
                },
                _ = backstop.tick() => {
                    if self.checkout_gone() {
                        break;
                    }
                    self.stats.backstop_polls.fetch_add(1, Ordering::AcqRel);
                    self.full_pass(every).await;
                }
            }
        }
    }

    async fn catch_up(&mut self) {
        let Some(since) = self.config.catch_up else {
            return;
        };
        let at = Utc::now();
        match self.tree.written_since(&self.git, since).await {
            Ok(deltas) => {
                let back = (at - since).to_std().unwrap_or_default();
                self.record_files(deltas, at, Source::Backstop, back).await;
            }
            Err(err) => self.warn("files written before the watch could not be read", &err),
        }
    }

    fn checkout_gone(&self) -> bool {
        let gone = !std::path::Path::new(&self.checkout.root).is_dir();
        if gone {
            tracing::info!(root = %self.checkout.root, "change record: the checkout is gone; its watcher stops");
        }
        gone
    }

    async fn on_burst(&mut self, first: Signal) -> bool {
        let burst = self.collect(first).await;
        let looked_back = self.config.debounce + std::time::Duration::from_secs(2);
        if burst.rescan || self.overflow.swap(false, Ordering::AcqRel) {
            if self.last_full.elapsed() >= MIN_RESCAN {
                self.stats.rescans.fetch_add(1, Ordering::AcqRel);
                self.full_pass(looked_back).await;
            }
            return true;
        }
        if !burst.paths.is_empty() && !self.on_paths(&burst, looked_back).await {
            return false;
        }
        if burst.refs {
            self.observe_refs(burst.at, looked_back).await;
        }
        true
    }

    async fn on_paths(&mut self, burst: &Burst, looked_back: std::time::Duration) -> bool {
        let observed = match self.tree.observe_paths(&self.git, &burst.paths).await {
            Ok(observed) => observed,
            Err(err) => {
                self.warn("changed paths could not be read", &err);
                return true;
            }
        };
        if torn_down(&self.checkout.root, &observed.deltas, TEARDOWN_WAIT).await {
            tracing::info!(root = %self.checkout.root, "change record: the checkout is being removed; its deletions are not recorded and its watcher stops");
            return false;
        }
        if let Some(notifier) = self.notifier.as_mut() {
            notifier.add_dirs(observed.new_dirs);
        }
        self.record_files(observed.deltas, burst.at, Source::Notification, looked_back)
            .await;
        true
    }

    async fn collect(&mut self, first: Signal) -> Burst {
        let mut burst = Burst {
            at: Utc::now(),
            paths: BTreeSet::new(),
            refs: false,
            rescan: false,
        };
        let deadline = Instant::now() + self.config.debounce;
        let mut next = Some(first);
        while let Some(signal) = next {
            match signal {
                Signal::Path(path) => {
                    burst.paths.insert(path);
                }
                Signal::Refs => burst.refs = true,
                Signal::Rescan => burst.rescan = true,
            }
            next = tokio::time::timeout_at(deadline, self.rx.recv())
                .await
                .ok()
                .flatten();
        }
        burst
    }

    async fn full_pass(&mut self, looked_back: std::time::Duration) {
        self.last_full = Instant::now();
        let at = Utc::now();
        match self.tree.backstop(&self.git).await {
            Ok(deltas) => {
                self.record_files(deltas, at, Source::Backstop, looked_back)
                    .await
            }
            Err(err) => self.warn("the backstop status could not be read", &err),
        }
        self.observe_refs(at, looked_back).await;
    }

    async fn observe_refs(&mut self, at: DateTime<Utc>, looked_back: std::time::Duration) {
        let moves = match self.refs.observe(&self.git).await {
            Ok(moves) => moves,
            Err(err) => return self.warn("the branch refs could not be read", &err),
        };
        if moves.is_empty() {
            return;
        }
        let back = chrono::Duration::from_std(looked_back).unwrap_or_default();
        let windows = Windows::of_refs(at, back);
        let worktrees = author_ref::worktrees(&self.git).await.map(Arc::new);
        let mut folders = vec![self.checkout.root.clone()];
        if let Some(trees) = &worktrees {
            folders.extend(moves.iter().filter_map(|movement| {
                author_ref::home(&record::moved_by(movement), trees).map(str::to_owned)
            }));
        }
        let moment = self.moment(windows, &folders).await;
        let moves = (moves.as_slice(), worktrees.as_ref());
        let reads = (&self.persist, &self.git);
        let (events, facts) = record::ref_events(reads, &self.checkout, moves, &moment).await;
        let Some(ids) = self.insert(&events).await else {
            return;
        };
        self.name_later(moment.burst(record::ref_unnamed(&ids, &events, &facts)));
    }

    async fn moment(&self, windows: Windows, folders: &[String]) -> Moment {
        let then = self
            .persist
            .fleet()
            .sessions_in_folders(folders, windows.shells_from)
            .await
            .inspect_err(|err| {
                tracing::warn!(root = %self.checkout.root, error = %err, "change record: the sessions in the checkout could not be read");
            })
            .ok();
        Moment {
            windows,
            placed: Placed {
                then: then.map(Arc::new),
                late: false,
            },
            machine: self.persist.host_machine(),
        }
    }

    async fn record_files(
        &mut self,
        deltas: Vec<FileDelta>,
        at: DateTime<Utc>,
        source: Source,
        looked_back: std::time::Duration,
    ) {
        if deltas.is_empty() {
            return;
        }
        let back = chrono::Duration::from_std(looked_back).unwrap_or_default();
        let edit = chrono::Duration::from_std(self.config.edit_window).unwrap_or_default();
        let windows = Windows::of_files(at, back, edit);
        let moment = self
            .moment(windows, std::slice::from_ref(&self.checkout.root))
            .await;
        let events = record::file_events(&self.checkout, &deltas, &moment, source);
        if let Some(ids) = self.insert(&events).await {
            self.name_later(moment.burst(record::file_unnamed(&ids, &deltas)));
        }
        if self.feed.receiver_count() > 0 && self.feed.send(deltas).is_err() {
            tracing::debug!(root = %self.checkout.root, "change record: the fleet feed closed");
        }
    }

    async fn insert(&self, events: &[crate::change_record::NewChangeEvent]) -> Option<Vec<i64>> {
        match self.persist.fleet().insert_change_events(events).await {
            Ok(ids) => {
                self.stats
                    .events_recorded
                    .fetch_add(ids.len() as u64, Ordering::AcqRel);
                Some(ids)
            }
            Err(err) => {
                tracing::warn!(root = %self.checkout.root, error = %err, "change record: events could not be stored");
                None
            }
        }
    }

    fn name_later(&self, changes: Changes) {
        if self.names.send(changes).is_err() {
            tracing::warn!(root = %self.checkout.root, "change record: the naming task has ended, so these changes stay without an author");
        }
    }

    fn warn(&self, what: &str, err: &GitError) {
        tracing::warn!(root = %self.checkout.root, error = %err, "change record: {what}");
    }
}

fn start_notifier(
    places: &Places,
    tree: &KnownTree,
    tx: mpsc::Sender<Signal>,
    overflow: Arc<AtomicBool>,
) -> Option<Notifier> {
    match Notifier::start(places, tree.directories(), tx, overflow) {
        Ok(notifier) => Some(notifier),
        Err(err) => {
            tracing::warn!(root = %places.root.display(), error = %err, "change record: file notifications could not start; polling instead");
            None
        }
    }
}
