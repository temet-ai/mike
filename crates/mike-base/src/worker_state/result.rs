use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::record::{Ran, WorkerRecord};
use super::spec::{Refusal, Skip};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RunResult {
    pub reason: Option<String>,
    pub counts: Value,
    pub useful: bool,
    pub error: Option<String>,
}

impl RunResult {
    pub(super) fn outcome(&self, empty: bool) -> &'static str {
        match (&self.error, self.useful, empty) {
            (Some(_), false, _) => "failed",
            (_, _, true) => "ran_empty",
            _ => "ran",
        }
    }
}

impl WorkerRecord {
    pub async fn ran_with(&self, result: RunResult, ran: Ran) {
        let outcome = result.outcome(ran.empty);
        self.count(|hours| match outcome {
            "failed" => hours.failures += 1,
            _ => {
                hours.runs += 1;
                hours.empty_runs += i32::from(outcome == "ran_empty");
            }
        });
        let error = result.error.clone();
        self.finish(outcome, ran, error, Some(result)).await;
    }

    pub fn refused(&self, refusal: impl Into<Refusal>) {
        let refusal = refusal.into();
        self.count(|hours| hours.skips += 1);
        self.change(|row| {
            row.last_outcome = Some("skipped".to_owned());
            row.last_skip = Some(refusal.skip.as_str().to_owned());
            row.skip_detail = refusal.detail;
        });
    }

    pub fn skipped(&self, skip: Skip) {
        self.refused(skip);
    }

    pub fn last_refusal(&self) -> Option<Refusal> {
        self.row().last_refusal()
    }
}
