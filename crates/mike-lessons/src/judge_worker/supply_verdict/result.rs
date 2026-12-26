use serde_json::{Value, json};

use crate::worker_state::{DueReason, Ran, Refusal, RunResult, Skip, Trigger, WorkerRecord};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pass {
    pub judged: usize,
    pub rejudged: usize,
    pub failed: usize,
    pub unresolved: usize,
    pub historical_failed: usize,
    pub historical_unresolved: usize,
    pub skipped: usize,
    pub database_failed: bool,
    pub rate_limited: bool,
    pub error: Option<String>,
    pub refusal: Option<String>,
}

impl Pass {
    pub fn is_empty(&self) -> bool {
        self.judged == 0
            && self.rejudged == 0
            && self.failed == 0
            && self.unresolved == 0
            && self.historical_failed == 0
            && self.historical_unresolved == 0
    }

    pub fn counts(&self) -> Value {
        json!({
            "judged": self.judged,
            "rejudged": self.rejudged,
            "failed": self.failed,
            "unresolved": self.unresolved,
            "historical_failed": self.historical_failed,
            "historical_unresolved": self.historical_unresolved,
            "skipped": self.skipped,
            "database_failed": self.database_failed,
            "rate_limited": self.rate_limited,
        })
    }

    pub(super) fn storage_failed(&mut self, error: String) {
        self.database_failed = true;
        self.error.get_or_insert(error);
    }

    pub(super) fn refused(&mut self, reason: String) {
        self.rate_limited = true;
        self.refusal.get_or_insert(reason);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum PassResult {
    Refused(Refusal),
    Ran(RunResult),
}

pub(super) fn result_of(pass: &Pass) -> PassResult {
    let useful = pass.judged > 0;
    if pass.rate_limited && pass.is_empty() && !pass.database_failed {
        return PassResult::Refused(Refusal {
            skip: Skip::UsageLimited,
            detail: pass.refusal.clone(),
        });
    }
    let error = pass.database_failed.then(|| {
        pass.error
            .clone()
            .unwrap_or_else(|| "the database failed".to_owned())
    });
    let reason = if pass.rate_limited {
        Some("usage_limited")
    } else if !useful && pass.failed + pass.unresolved > 0 {
        Some("nothing_stored")
    } else {
        None
    };
    PassResult::Ran(RunResult {
        reason: reason.map(str::to_owned),
        counts: pass.counts(),
        useful,
        error,
    })
}

pub(super) async fn write_result(record: &WorkerRecord, pass: &Pass, due: DueReason) {
    match result_of(pass) {
        PassResult::Refused(refusal) => record.refused(refusal),
        PassResult::Ran(result) => {
            let mut ran = Ran::scheduled(pass.is_empty(), due);
            if due == DueReason::Manual {
                ran.trigger = Trigger::Manual;
            }
            record.ran_with(result, ran).await;
        }
    }
}

#[cfg(test)]
#[path = "result_tests.rs"]
mod tests;
