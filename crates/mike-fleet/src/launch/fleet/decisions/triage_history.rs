use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::failure_text::{cleaned, signature};
use super::triage_rules::Action;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet::TreeCheckRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;

pub const RUNS_READ: i64 = 8;
pub const RETRIES_OF_ONE_FAILURE: usize = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlierRun {
    pub state: String,
    pub exit_code: Option<i32>,
    pub output: String,
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    pub runs: usize,
    pub last_passed: Option<bool>,
    pub passed_on_these_files: bool,
    pub same_failure_on_these_files: usize,
    pub same_failure_on_other_files: usize,
}

impl History {
    pub fn of(row: &TreeCheckRow, earlier: &[EarlierRun]) -> Self {
        let ended: Vec<&EarlierRun> = earlier.iter().filter(|r| r.exit_code.is_some()).collect();
        let mine = signature(&cleaned(&row.output));
        let failed_the_same =
            |r: &&&EarlierRun| r.exit_code != Some(0) && signature(&cleaned(&r.output)) == mine;
        let (here, elsewhere): (Vec<&EarlierRun>, Vec<&EarlierRun>) = ended
            .iter()
            .filter(failed_the_same)
            .copied()
            .partition(|r| r.state == row.state);
        Self {
            runs: ended.len(),
            last_passed: ended.first().map(|r| r.exit_code == Some(0)),
            passed_on_these_files: ended
                .iter()
                .any(|r| r.exit_code == Some(0) && r.state == row.state),
            same_failure_on_these_files: here.len(),
            same_failure_on_other_files: elsewhere.len(),
        }
    }

    pub fn from_state(state: &Value) -> Self {
        let count = |key: &str| {
            state
                .get(key)
                .and_then(Value::as_u64)
                .and_then(|count| usize::try_from(count).ok())
                .unwrap_or(0)
        };
        Self {
            runs: count("earlier_runs_of_this_check"),
            last_passed: state.get("the_run_before_passed").and_then(Value::as_bool),
            passed_on_these_files: state.get("it_passed_before_on_these_same_files")
                == Some(&Value::Bool(true)),
            same_failure_on_these_files: count("it_failed_the_same_way_on_these_same_files"),
            same_failure_on_other_files: count("it_failed_the_same_way_on_other_files"),
        }
    }

    pub fn state(&self) -> Value {
        json!({
            "earlier_runs_of_this_check": self.runs,
            "the_run_before_passed": self.last_passed,
            "it_passed_before_on_these_same_files": self.passed_on_these_files,
            "it_failed_the_same_way_on_these_same_files": self.same_failure_on_these_files,
            "it_failed_the_same_way_on_other_files": self.same_failure_on_other_files,
        })
    }

    pub fn allows(&self, action: Action) -> bool {
        action != Action::Retry || self.same_failure_on_these_files < RETRIES_OF_ONE_FAILURE
    }
}

pub async fn earlier(persist: &PersistHandle, row: &TreeCheckRow) -> History {
    match persist
        .fleet()
        .earlier_runs(&row.run_id, &row.command, row.id, RUNS_READ)
        .await
    {
        Ok(runs) => History::of(row, &runs),
        Err(error) => {
            tracing::warn!(%error, receipt = row.id, "fleet triage: the earlier runs of the check could not be read");
            History::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> TreeCheckRow {
        TreeCheckRow {
            id: 9,
            run_id: "run".into(),
            state: "now".into(),
            state_after: Some("now".into()),
            command: "make check".into(),
            started_at: Utc::now(),
            finished_at: Some(Utc::now()),
            exit_code: Some(1),
            output: "error: lock held by 12".into(),
            askers: Vec::new(),
            told: Vec::new(),
        }
    }

    fn run(state: &str, exit: i32, output: &str) -> EarlierRun {
        EarlierRun {
            state: state.into(),
            exit_code: Some(exit),
            output: output.into(),
            finished_at: None,
        }
    }

    #[test]
    fn a_failure_already_seen_on_the_same_files_is_not_retried_again() {
        let seen = History::of(&row(), &[run("now", 1, "error: lock held by 99")]);
        assert_eq!(seen.same_failure_on_these_files, 1);
        assert!(!seen.allows(Action::Retry));
        assert!(seen.allows(Action::FixCode) && seen.allows(Action::FixEnvironment));
    }

    #[test]
    fn another_failure_or_other_files_leave_the_retry_open() {
        let seen = History::of(
            &row(),
            &[
                run("now", 1, "error: disk is full"),
                run("before", 1, "error: lock held by 99"),
            ],
        );
        assert_eq!(seen.same_failure_on_other_files, 1);
        assert!(seen.allows(Action::Retry));
    }

    #[test]
    fn the_history_is_read_back_from_the_stored_facts() {
        let seen = History::of(
            &row(),
            &[
                run("now", 0, ""),
                run("now", 1, "error: lock held by 99"),
                run("before", 1, "error: lock held by 99"),
            ],
        );
        assert_eq!(History::from_state(&seen.state()), seen);
        assert_eq!(History::from_state(&Value::Null), History::default());
    }

    #[test]
    fn a_check_run_for_the_first_time_has_no_run_before() {
        let first = History::of(&row(), &[]);
        assert_eq!(first, History::default());
        assert_eq!(first.state()["the_run_before_passed"], Value::Null);
    }
}
