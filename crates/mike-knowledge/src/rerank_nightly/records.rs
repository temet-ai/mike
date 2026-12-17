use chrono::{DateTime, Timelike, Utc};
use futures::future::BoxFuture;

use super::{Pass, TICK_INTERVAL, window_start};
use crate::analysis::rerank::RerankNightly as QuietBudget;
use crate::memory_workers::Skip;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::worker_state::{
    Cadence, DueReason, Ran, Trigger, WorkerRecord, WorkerSpec, find_or_open,
};

#[cfg(test)]
#[path = "records_tests.rs"]
mod records_tests;

#[cfg(test)]
#[path = "records_between_runs_tests.rs"]
mod records_between_runs_tests;

pub const WORKER: WorkerSpec = WorkerSpec::new(
    crate::memory_workers::RERANK_NIGHTLY,
    Cadence::Window {
        tick: TICK_INTERVAL,
    },
)
.role(&crate::worker_roles::RERANK_NIGHTLY)
.seed(seed_from_pass_trace);

pub const PAIRS: WorkerSpec = WorkerSpec::new(
    "rerank_nightly:pairs",
    Cadence::WindowOnce {
        tick: TICK_INTERVAL,
    },
);

pub fn seed_from_pass_trace(
    persist: &PersistHandle,
) -> BoxFuture<'_, Result<Option<DateTime<Utc>>, PersistError>> {
    Box::pin(async move { persist.knowledge().newest_rerank_pass_trace_at().await })
}

#[derive(Clone)]
pub struct Records {
    pub main: WorkerRecord,
    pub pairs: WorkerRecord,
}

impl Records {
    pub async fn open(persist: Option<&PersistHandle>) -> Self {
        Self {
            main: find_or_open(persist, WORKER).await,
            pairs: find_or_open(persist, PAIRS).await,
        }
    }

    pub fn skipped(&self, reason: Skip, now: DateTime<Utc>, budget: &QuietBudget) {
        self.main.refused(reason.clone().recorded());
        if reason == Skip::OutsideWindow {
            let next = window_start(now, budget.start_hour_utc) + chrono::Duration::days(1);
            self.main.quiet_until(next);
        }
        if reason == Skip::Off {
            self.pairs.refused(reason.recorded());
        } else {
            self.pairs_between_runs(now, budget);
        }
    }

    pub fn pairs_between_runs(&self, now: DateTime<Utc>, budget: &QuietBudget) {
        let window = window_start(now, budget.start_hour_utc);
        let done = self.pairs.last_window_start() == Some(window);
        if done || !budget.in_window(now.hour()) {
            self.pairs.quiet_until(window + chrono::Duration::days(1));
        }
        self.pairs.waiting();
    }

    pub async fn finished(
        &self,
        pass: &Pass,
        due: DueReason,
        window: DateTime<Utc>,
        with_pairs: bool,
    ) {
        if with_pairs && pass.stopped.is_none() {
            self.pairs
                .ran(Ran {
                    empty: pass.lesson_pairs == 0,
                    due: DueReason::WindowOnce,
                    window_start: Some(window),
                    trigger: Trigger::Schedule,
                })
                .await;
        }
        self.main
            .ran(Ran {
                empty: is_empty(pass),
                due,
                window_start: Some(window),
                trigger: Trigger::Schedule,
            })
            .await;
    }

    pub async fn ran_manually(&self, pass: &Pass) {
        self.main
            .ran(Ran {
                empty: is_empty(pass),
                due: DueReason::Manual,
                window_start: None,
                trigger: Trigger::Manual,
            })
            .await;
    }
}

fn is_empty(pass: &Pass) -> bool {
    pass.graded == 0
        && pass.tuned.is_none()
        && pass.thread_candidates == 0
        && pass.lesson_pairs == 0
}
