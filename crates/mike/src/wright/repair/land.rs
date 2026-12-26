use std::path::Path;
use std::time::Duration;

use super::runner::{Cmd, CommandRunner, Program, StepError, checked, git, output};
use super::worktree::{MAIN, REMOTE, RepoLayout, fetch_main};

const GATE_TIMEOUT: Duration = Duration::from_secs(90 * 60);
pub(crate) const GATE_OUTPUT_MAX: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) branch: String,
    pub(crate) base: String,
    pub(crate) sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Landed {
    pub(crate) merge_sha: String,
    pub(crate) note: Option<String>,
}

pub(crate) struct GateResult {
    pub(crate) exit: Option<i32>,
    pub(crate) output: String,
    pub(crate) passed: bool,
}

pub(crate) fn kept_output(output: String) -> (Option<String>, i32) {
    let bytes = i32::try_from(output.len()).unwrap_or(i32::MAX);
    ((output.len() <= GATE_OUTPUT_MAX).then_some(output), bytes)
}

fn failed(context: &str) -> impl Fn(StepError) -> String + '_ {
    move |e| format!("{context}: {e}")
}

pub(crate) async fn gate<R: CommandRunner>(
    runner: &R,
    repo: &RepoLayout,
    worktree: &Path,
    cand: &Candidate,
) -> Result<GateResult, StepError> {
    let local = git(
        runner,
        worktree,
        &["rev-parse", &format!("refs/heads/{}", cand.branch)],
    )
    .await?;
    if local != cand.sha {
        return Err(StepError {
            step: "gate".to_owned(),
            code: None,
            detail: format!(
                "branch {} is at {local}, not the prepared commit {}",
                cand.branch, cand.sha
            ),
        });
    }
    let hooks = repo.hooks_config();
    let refspec = format!("refs/heads/{0}:refs/heads/{0}", cand.branch);
    let push = Cmd::new(
        Program::Git,
        worktree,
        &["-c", &hooks, "push", REMOTE, &refspec],
    )
    .with_timeout(GATE_TIMEOUT);
    let out = output(runner, &push).await?;
    let remote = git(
        runner,
        worktree,
        &["ls-remote", REMOTE, &format!("refs/heads/{}", cand.branch)],
    )
    .await?;
    let remote = remote.split_whitespace().next().unwrap_or_default();
    Ok(GateResult {
        exit: out.code,
        passed: out.ok() && remote == cand.sha,
        output: out.combined(),
    })
}

fn existing_pull(refused: &StepError) -> Option<String> {
    refused
        .detail
        .contains("already exists")
        .then(|| refused.detail.split_whitespace())
        .and_then(|mut words| words.find(|word| word.starts_with("https://")))
        .map(str::to_owned)
}

pub(crate) async fn open_pr<R: CommandRunner>(
    runner: &R,
    worktree: &Path,
    branch: &str,
    title: &str,
    body: &str,
) -> Result<String, String> {
    let args: [&str; 10] = [
        "pr", "create", "--base", MAIN, "--head", branch, "--title", title, "--body", body,
    ];
    match checked(runner, &Cmd::new(Program::Gh, worktree, &args)).await {
        Ok(out) => Ok(out.lines().last().unwrap_or_default().trim().to_owned()),
        Err(e) => {
            existing_pull(&e).ok_or_else(|| failed("the pull request could not be opened")(e))
        }
    }
}

pub(crate) async fn main_now<R: CommandRunner>(
    runner: &R,
    worktree: &Path,
) -> Result<String, String> {
    fetch_main(runner, worktree)
        .await
        .map_err(failed("origin/main could not be read"))
}

pub(crate) async fn moved_note<R: CommandRunner>(
    runner: &R,
    cwd: &Path,
    base: Option<&str>,
    merge_sha: &str,
) -> Option<String> {
    let base = base?;
    let _ = main_now(runner, cwd).await;
    match git(runner, cwd, &["rev-parse", &format!("{merge_sha}^1")]).await {
        Ok(parent) if parent == base => None,
        Ok(parent) => Some(format!(
            "main moved from {base} to {parent} between the push and the merge {merge_sha}"
        )),
        Err(_) => Some(format!(
            "the merge {merge_sha} could not be compared with the main it was built on, {base}"
        )),
    }
}
