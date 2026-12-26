use std::collections::BTreeMap;
use std::path::Path;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::runner::{Cmd, CommandRunner, Program, StepError, checked};

const PULL_FIELDS: &str =
    "state,mergeCommit,headRefOid,headRefName,mergeable,createdAt,statusCheckRollup";
const RUN_FIELDS: &str = "status,conclusion,workflowName";
const SETTLE: TimeDelta = TimeDelta::minutes(2);
const START_WITHIN: TimeDelta = TimeDelta::minutes(30);
const END_WITHIN: TimeDelta = TimeDelta::hours(6);

#[derive(Debug, Clone, Deserialize)]
struct Oid {
    oid: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Check {
    name: Option<String>,
    context: Option<String>,
    workflow_name: Option<String>,
    status: Option<String>,
    conclusion: Option<String>,
    state: Option<String>,
    started_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Pull {
    state: String,
    merge_commit: Option<Oid>,
    head_ref_oid: String,
    pub(crate) head_ref_name: String,
    #[serde(default)]
    mergeable: String,
    created_at: DateTime<Utc>,
    status_check_rollup: Option<Vec<Check>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PullState {
    Merged(String),
    Closed,
    Open,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict {
    Passed,
    Waiting(String),
    Stuck(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    NotStarted,
    Running,
    Passed,
    Skipped,
    Failed,
}

fn ended(conclusion: &str) -> Outcome {
    match conclusion.to_ascii_uppercase().as_str() {
        "SUCCESS" => Outcome::Passed,
        "NEUTRAL" | "SKIPPED" => Outcome::Skipped,
        _ => Outcome::Failed,
    }
}

fn progress(status: &str, conclusion: Option<&str>) -> Outcome {
    match status.to_ascii_uppercase().as_str() {
        "COMPLETED" => ended(conclusion.unwrap_or_default()),
        "QUEUED" | "WAITING" | "PENDING" | "REQUESTED" => Outcome::NotStarted,
        _ => Outcome::Running,
    }
}

impl Check {
    fn title(&self) -> String {
        let name = self.name.as_deref().or(self.context.as_deref());
        let name = name.unwrap_or("a check without a name");
        match self.workflow_name.as_deref().filter(|w| !w.is_empty()) {
            Some(workflow) if self.name.is_some() && workflow != name => {
                format!("{workflow} / {name}")
            }
            _ => name.to_owned(),
        }
    }

    fn outcome(&self) -> Outcome {
        match (&self.status, &self.state) {
            (Some(status), _) => progress(status, self.conclusion.as_deref()),
            (None, Some(state)) => match state.to_ascii_uppercase().as_str() {
                "PENDING" | "EXPECTED" => Outcome::Running,
                other => ended(other),
            },
            (None, None) => Outcome::NotStarted,
        }
    }
}

fn newest(checks: Vec<Check>) -> BTreeMap<String, Outcome> {
    let mut kept: BTreeMap<String, Check> = BTreeMap::new();
    for check in checks {
        let title = check.title();
        let older = kept
            .get(&title)
            .is_some_and(|known| known.started_at > check.started_at);
        if !older {
            kept.insert(title, check);
        }
    }
    kept.into_iter()
        .map(|(title, check)| (title, check.outcome()))
        .collect()
}

fn workflow_outcomes(runs: Vec<Check>) -> impl Iterator<Item = (String, Outcome)> {
    runs.into_iter().filter_map(|run| {
        let title = format!("workflow {}", run.workflow_name.clone().unwrap_or_default());
        match (run.outcome(), run.conclusion.as_deref()) {
            (Outcome::Failed, Some("startup_failure" | "action_required")) => {
                Some((title, Outcome::Failed))
            }
            (outcome @ (Outcome::NotStarted | Outcome::Running), _) => Some((title, outcome)),
            _ => None,
        }
    })
}

fn named(outcomes: &BTreeMap<String, Outcome>, wanted: &[Outcome]) -> Vec<String> {
    outcomes
        .iter()
        .filter(|(_, outcome)| wanted.contains(outcome))
        .map(|(title, _)| title.clone())
        .collect()
}

fn judge(outcomes: &BTreeMap<String, Outcome>, age: TimeDelta) -> Verdict {
    let failed = named(outcomes, &[Outcome::Failed]);
    if !failed.is_empty() {
        return Verdict::Stuck(format!("these checks failed: {}", failed.join(", ")));
    }
    let started = [Outcome::Running, Outcome::Passed];
    if named(outcomes, &started).is_empty() {
        return if age > START_WITHIN {
            Verdict::Stuck(format!(
                "no check has started within {} minutes",
                START_WITHIN.num_minutes()
            ))
        } else {
            Verdict::Waiting("no check has started yet".to_owned())
        };
    }
    let left = named(outcomes, &[Outcome::NotStarted, Outcome::Running]);
    if !left.is_empty() {
        let hours = END_WITHIN.num_hours();
        return if age > END_WITHIN {
            Verdict::Stuck(format!(
                "these checks have not ended within {hours} hours: {}",
                left.join(", ")
            ))
        } else {
            Verdict::Waiting(format!(
                "waiting for {} of {} checks",
                left.len(),
                outcomes.len()
            ))
        };
    }
    if age < SETTLE {
        return Verdict::Waiting("more checks may still be added".to_owned());
    }
    Verdict::Passed
}

impl Pull {
    pub(crate) fn state(&self) -> PullState {
        match (self.state.as_str(), &self.merge_commit) {
            ("MERGED", Some(commit)) => PullState::Merged(commit.oid.clone()),
            ("CLOSED", _) => PullState::Closed,
            _ => PullState::Open,
        }
    }

    pub(crate) fn verdict(self, runs: Vec<Check>, pushed: &str, now: DateTime<Utc>) -> Verdict {
        if self.head_ref_oid != pushed {
            return Verdict::Stuck(format!(
                "its last commit is {}, not {pushed}, which Wright pushed",
                self.head_ref_oid
            ));
        }
        if self.mergeable == "CONFLICTING" {
            return Verdict::Stuck("it conflicts with main".to_owned());
        }
        let mut outcomes = newest(self.status_check_rollup.unwrap_or_default());
        outcomes.extend(workflow_outcomes(runs));
        judge(&outcomes, now - self.created_at)
    }
}

async fn answer<R: CommandRunner, T: DeserializeOwned>(
    runner: &R,
    cwd: &Path,
    args: &[&str],
) -> Result<T, StepError> {
    let cmd = Cmd::new(Program::Gh, cwd, args);
    let text = checked(runner, &cmd).await?;
    serde_json::from_str(&text).map_err(|e| StepError {
        step: cmd.line(),
        code: Some(0),
        detail: format!("its answer could not be read: {e}"),
    })
}

pub(crate) async fn read<R: CommandRunner>(
    runner: &R,
    cwd: &Path,
    url: &str,
) -> Result<Pull, StepError> {
    answer(runner, cwd, &["pr", "view", url, "--json", PULL_FIELDS]).await
}

pub(crate) async fn runs_of<R: CommandRunner>(
    runner: &R,
    cwd: &Path,
    sha: &str,
) -> Result<Vec<Check>, StepError> {
    let args = [
        "run", "list", "--commit", sha, "--limit", "100", "--json", RUN_FIELDS,
    ];
    answer(runner, cwd, &args).await
}

pub(crate) async fn merge<R: CommandRunner>(
    runner: &R,
    cwd: &Path,
    url: &str,
    sha: &str,
) -> Result<(), StepError> {
    let args = ["pr", "merge", url, "--squash", "--match-head-commit", sha];
    checked(runner, &Cmd::new(Program::Gh, cwd, &args))
        .await
        .map(|_| ())
}

pub(crate) async fn comment<R: CommandRunner>(runner: &R, cwd: &Path, url: &str, text: &str) {
    let args = ["pr", "comment", url, "--body", text];
    if let Err(e) = checked(runner, &Cmd::new(Program::Gh, cwd, &args)).await {
        tracing::warn!(error = %e, url, "wright repair: the pull request could not be commented on");
    }
}

#[cfg(test)]
#[path = "pull_tests.rs"]
mod tests;
