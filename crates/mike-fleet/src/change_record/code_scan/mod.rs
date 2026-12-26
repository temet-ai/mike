pub mod answer;
mod inherited;
pub mod judge;
mod post;
pub mod project_rules;
mod remind_gate;
mod scan;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use chrono::Utc;
use mike_code::RuleSet;
use tokio_util::sync::CancellationToken;

use self::remind_gate::RemindGate;
use super::watch::{Git, watched_roots};
use crate::base_state::BaseState;
use crate::mike_state::InForce;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::worker_state::{Cadence, DueReason, Ran, Skip, WorkerSpec};

pub use post::Poster;
pub use project_rules::{ActiveRules, ProjectRules, ProjectRulesStatus, project_rules_status};
pub use scan::{fill, scan_change};

use crate::store::persistence::change_record::code_scan::PendingChange;

const TICK: Duration = Duration::from_secs(3);
const BATCH: i64 = 200;
const SETTLE_EVERY: Duration = Duration::from_secs(30);
/// How long a checkout goes without reading new changes when this process
/// wrote none: events another process wrote for it are seen within this.
const PENDING_BACKSTOP: Duration = Duration::from_secs(600);

pub const WORKER: WorkerSpec = WorkerSpec::new("code_scanner", Cadence::Every(TICK));

pub fn spawn_code_scanner(state: &BaseState) {
    let Some(persist) = state.persist().cloned() else {
        return;
    };
    let rules = match RuleSet::builtin() {
        Ok(rules) => rules,
        Err(err) => {
            tracing::warn!(error = %err, "code scan: the built-in rules did not load, so no edit is scanned");
            crate::worker_state::declined(Some(&persist), WORKER, Skip::RulesFailed);
            return;
        }
    };
    tracing::info!(
        rules = rules.ids().len(),
        version = rules.version(),
        "code scan: rules loaded"
    );
    let worker = Worker {
        persist,
        project: ProjectRules::new(rules),
        toggles: state.in_force.clone(),
        cursors: HashMap::new(),
        read_at: HashMap::new(),
        settled: None,
        poster: Poster::new(state.code_notes.clone()),
        remind_gate: RemindGate::new(Instant::now()),
    };
    let shutdown = state.shutdown();
    state.tracker.spawn(worker.run(shutdown));
}

struct Worker {
    persist: PersistHandle,
    project: ProjectRules,
    toggles: InForce,
    cursors: HashMap<String, i64>,
    read_at: HashMap<String, Instant>,
    poster: Poster,
    settled: Option<Instant>,
    remind_gate: RemindGate,
}

impl Worker {
    async fn run(mut self, shutdown: CancellationToken) {
        let record = crate::worker_state::record(Some(&self.persist), WORKER).await;
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep(TICK) => {}
            }
            match self.tick().await {
                Some(scanned) => {
                    record
                        .ran(Ran::scheduled(!scanned, DueReason::Scheduled))
                        .await;
                }
                None => record.skipped(Skip::ToggleOff),
            }
        }
    }

    async fn tick(&mut self) -> Option<bool> {
        let current = self.toggles.toggles();
        if !(current.change_record && current.code_scan) {
            self.cursors.clear();
            self.read_at.clear();
            return None;
        }
        let roots = watched_roots();
        let mut scanned = false;
        for root in &roots {
            scanned |= self.scan_checkout(root).await;
        }
        self.poster.record_delivered(&self.persist).await;
        if current.code_findings {
            self.poster.post(&self.persist, &roots).await;
            self.poster
                .post_named_late(&self.persist, &roots, Utc::now())
                .await;
        } else {
            self.poster.mark_stale();
        }
        self.settle(&roots).await;
        Some(scanned)
    }

    async fn settle(&mut self, roots: &[String]) {
        if self.settled.is_some_and(|at| at.elapsed() < SETTLE_EVERY) {
            return;
        }
        let now = Instant::now();
        self.settled = Some(now);
        let settled = self.persist.fleet().settle_code_findings().await;
        if let Ok(outcomes) = &settled {
            self.remind_gate.note_ignored(outcomes.ignored, now);
        }
        log_settled(settled);
        if self.toggles.toggles().code_findings {
            self.remind(roots, now).await;
        }
        self.poster.record_replies(&self.persist).await;
    }

    async fn remind(&mut self, roots: &[String], now: Instant) {
        let newest_commit = self.persist.fleet().newest_written_commit(roots);
        if roots.is_empty() || !self.remind_gate.due(newest_commit, now) {
            return;
        }
        if self.poster.remind(&self.persist, roots).await {
            self.remind_gate.reminded(newest_commit, now);
        }
    }

    async fn cursor(&mut self, root: &str) -> Option<i64> {
        if let Some(cursor) = self.cursors.get(root) {
            return Some(*cursor);
        }
        match self.persist.fleet().code_scan_cursor(root).await {
            Ok(cursor) => Some(cursor),
            Err(err) => {
                tracing::warn!(%root, error = %err, "code scan: the scan position could not be read");
                None
            }
        }
    }

    /// Whether new changes can be waiting past `cursor`: one this process wrote,
    /// a first read since the start, or the backstop.
    fn may_have_pending(&self, root: &str, cursor: i64) -> bool {
        let written = self
            .persist
            .fleet()
            .newest_written_change_event(root)
            .is_some_and(|newest| newest > cursor);
        let stale = self
            .read_at
            .get(root)
            .is_none_or(|at| at.elapsed() >= PENDING_BACKSTOP);
        written || stale
    }

    async fn scan_checkout(&mut self, root: &str) -> bool {
        let Some(cursor) = self.cursor(root).await else {
            return false;
        };
        if !self.may_have_pending(root, cursor) {
            return false;
        }
        self.read_at.insert(root.to_string(), Instant::now());
        let pending = match self
            .persist
            .fleet()
            .code_scan_pending(root, cursor, BATCH)
            .await
        {
            Ok(rows) => rows,
            Err(err) => {
                tracing::warn!(%root, error = %err, "code scan: new changes could not be read");
                return false;
            }
        };
        let found = !pending.is_empty();
        let last = self.scan_all(root, cursor, pending).await;
        self.cursors.insert(root.to_string(), last);
        found
    }

    async fn scan_all(&mut self, root: &str, cursor: i64, pending: Vec<PendingChange>) -> i64 {
        let git = Git::new(root);
        let rules = self.project.for_checkout(root).await;
        let mut last = cursor;
        let mut deleted: Vec<String> = Vec::new();
        for change in pending {
            if change.after_sha.is_none() {
                deleted.push(change.path);
                last = change.id;
                continue;
            }
            if !self.supersede(root, &mut deleted).await {
                return cursor;
            }
            let Some(news) = self.record(&git, rules.clone(), root, &change).await else {
                return last;
            };
            if news {
                self.poster.mark_stale();
            }
            last = change.id;
        }
        if self.supersede(root, &mut deleted).await {
            last
        } else {
            cursor
        }
    }

    /// Records one scan. `None` when it could not be recorded; otherwise
    /// whether it inserted a finding the poster delivers, the only thing
    /// that gives the findings read something to return.
    async fn record(
        &self,
        git: &Git,
        rules: ActiveRules,
        root: &str,
        change: &PendingChange,
    ) -> Option<bool> {
        let change = self.with_moved_from(change).await;
        let record = scan_change(git, rules, root, &change).await;
        match self.persist.fleet().record_code_scan(&record).await {
            Ok(Some(recorded)) => {
                self.poster.withdraw(&recorded.fixed);
                Some(Poster::tells_a_session(&record.added))
            }
            Ok(None) => Some(false),
            Err(err) => {
                tracing::warn!(%root, path = %change.path, error = %err, "code scan: the scan could not be recorded");
                None
            }
        }
    }

    async fn with_moved_from(&self, change: &PendingChange) -> PendingChange {
        let mut change = change.clone();
        if change.before_sha.is_none() && change.after_sha.is_some() {
            match self.persist.fleet().code_scan_moved_from(change.id).await {
                Ok(before) => change.before_sha = before,
                Err(err) => {
                    tracing::warn!(path = %change.path, error = %err, "code scan: where a new file came from could not be read");
                }
            }
        }
        change
    }

    async fn supersede(&self, root: &str, deleted: &mut Vec<String>) -> bool {
        if deleted.is_empty() {
            return true;
        }
        deleted.sort();
        deleted.dedup();
        match self
            .persist
            .fleet()
            .supersede_deleted_paths(root, deleted)
            .await
        {
            Ok(superseded) => {
                self.poster.withdraw(&superseded);
                deleted.clear();
                true
            }
            Err(err) => {
                tracing::warn!(%root, paths = deleted.len(), error = %err, "code scan: deleted files could not be recorded");
                false
            }
        }
    }
}

fn log_settled(
    result: Result<
        crate::store::persistence::change_record::code_scan::Settled,
        crate::store::persistence::PersistError,
    >,
) {
    match result {
        Ok(settled) if settled.fixed_by_other + settled.ignored > 0 => log_outcomes(settled),
        Ok(_) => {}
        Err(err) => log_settle_failed(&err),
    }
}

fn log_outcomes(settled: crate::store::persistence::change_record::code_scan::Settled) {
    tracing::info!(
        fixed_by_other = settled.fixed_by_other,
        ignored = settled.ignored,
        "code findings: outcomes settled"
    );
}

fn log_settle_failed(err: &crate::store::persistence::PersistError) {
    tracing::warn!(error = %err, "code findings: outcomes could not be settled");
}
