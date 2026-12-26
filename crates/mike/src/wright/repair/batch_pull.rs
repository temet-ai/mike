use crate::store::persistence::web_repo::WebPersist as _;
use chrono::Utc;

use super::batch_land::{BatchEnd, Lander, Lost};
use super::batch_mail::tell_operator;
use super::land::Landed;
use super::port::RepairEngineer;
use super::pull::{self, Pull, PullState, Run, Verdict};
use super::runner::{CommandRunner, StepError};
use super::worktree;
use super::{batch_states, land};
use crate::store::persistence::PersistError;
use crate::store::persistence::wright::BatchUpdate;

const FOLLOWED: &[&str] = &[
    batch_states::GATING,
    batch_states::REFUSED,
    batch_states::FAILED,
];

const NOT_MERGED: &str = "GitHub refused the merge";
const UNREAD: &str = "it could not be read and is read again";
const NOT_MOVED: &str = "its branch could not be moved aside, so the next batch waits";
const CLOSED: &str = "its pull request was closed";

fn log_left_open(batch: i64, url: &str, why: &str) {
    tracing::warn!(batch, url, %why, "wright repair: the day's pull request was not merged and stays open");
}

fn log_unread(batch: i64, url: &str, error: &StepError) {
    tracing::warn!(batch, url, %error, "wright repair: the day's pull request could not be followed; it is tried again");
}

pub(super) fn left_open_comment(why: &str) -> String {
    format!(
        "Wright has not merged this: {why}. It stays open. Wright looks again about every ten minutes: it merges this once every check has passed on the commit it pushed, and it notices when you merge or close it."
    )
}

impl<R, E, B> Lander<'_, R, E, B>
where
    R: CommandRunner,
    E: RepairEngineer,
{
    pub(super) async fn settle(&mut self, url: &str) -> Result<BatchEnd, PersistError> {
        if !self.move_aside().await? {
            return self.not_moved(url).await;
        }
        let (pull, runs) = match self.look(url).await {
            Ok(seen) => seen,
            Err(e) => return self.unread(url, &e).await,
        };
        match pull.state() {
            PullState::Merged(sha) => self.merged(&pull, sha).await,
            PullState::Closed => self.closed(url).await,
            PullState::Open => self.open_pull(url, pull, runs).await,
        }
    }

    async fn look(&self, url: &str) -> Result<(Pull, Vec<Run>), StepError> {
        let (runner, root) = (&self.ctx.runner, &self.ctx.repo.root);
        let runs = match &self.row.pushed_sha {
            Some(sha) => pull::runs_of(runner, root, sha).await?,
            None => Vec::new(),
        };
        Ok((pull::read(runner, root, url).await?, runs))
    }

    async fn unread(&self, url: &str, error: &StepError) -> Result<BatchEnd, PersistError> {
        log_unread(self.row.id, url, error);
        if self.held() {
            return self.wait(None).await;
        }
        if self.out_of_time() && self.said(UNREAD) {
            let why = format!("it could not be read any more: {error}");
            return self.leave_open(url, &why).await;
        }
        self.wait(Some(format!("{UNREAD}: {error}"))).await
    }

    pub(super) async fn move_aside(&mut self) -> Result<bool, PersistError> {
        let shared = |name: &String| worktree::in_shared_use(name);
        if !self.branches.iter().any(shared) {
            return Ok(true);
        }
        self.branches = self.parked_branches().await;
        if self.branches.iter().any(shared) {
            return Ok(false);
        }
        self.row.branch = self.current_branch().to_owned();
        self.advance(BatchUpdate {
            to: "",
            from: FOLLOWED,
            branch: Some(self.row.branch.clone()),
            branches: Some(self.branches.clone()),
            ..BatchUpdate::default()
        })
        .await
        .map(|_| true)
    }

    async fn not_moved(&self, url: &str) -> Result<BatchEnd, PersistError> {
        if !self.out_of_time() || self.said(NOT_MOVED) {
            let first = "its branch is being moved aside; the log says why that failed";
            let known = self.said(NOT_MOVED);
            return self.wait((!known).then(|| first.to_owned())).await;
        }
        let reason = format!("{NOT_MOVED}. The pull request is not followed meanwhile: {url}");
        self.tell(&self.row.state, &reason).await;
        self.wait(Some(reason)).await
    }

    async fn tell(&self, state: &str, reason: &str) {
        let persist = &self.ctx.persist;
        tell_operator(persist, &self.row, state, reason, &self.row.branch).await;
    }

    pub(super) async fn wait(&self, reason: Option<String>) -> Result<BatchEnd, PersistError> {
        self.note(reason).await?;
        Ok(BatchEnd::Waiting)
    }

    async fn note(&self, reason: Option<String>) -> Result<(), PersistError> {
        self.advance(BatchUpdate {
            to: "",
            from: FOLLOWED,
            reason,
            ..BatchUpdate::default()
        })
        .await
        .map(|_| ())
    }

    pub(super) fn held(&self) -> bool {
        matches!(
            self.row.state.as_str(),
            batch_states::REFUSED | batch_states::FAILED
        )
    }

    async fn open_pull(
        &self,
        url: &str,
        pull: Pull,
        runs: Vec<Run>,
    ) -> Result<BatchEnd, PersistError> {
        let Some(pushed) = self.row.pushed_sha.as_deref() else {
            let why = "Wright has no record of the commit it pushed";
            return self.leave_open(url, why).await;
        };
        match pull.verdict(runs, pushed, Utc::now()) {
            Verdict::Waiting(why) => {
                let news = !self.held() || self.said(CLOSED);
                self.wait(news.then_some(why)).await
            }
            Verdict::Stuck(why) => self.leave_open(url, &why).await,
            Verdict::Passed => self.merge(url, pushed).await,
        }
    }

    async fn merge(&self, url: &str, pushed: &str) -> Result<BatchEnd, PersistError> {
        let (runner, root) = (&self.ctx.runner, &self.ctx.repo.root);
        let refused = pull::merge(runner, root, url, pushed).await.err();
        let now = match pull::read(runner, root, url).await {
            Ok(now) => now,
            Err(e) => return self.unread(url, &e).await,
        };
        match (now.state(), refused) {
            (PullState::Merged(sha), _) => self.merged(&now, sha).await,
            (_, Some(e)) if self.said(NOT_MERGED) => {
                self.leave_open(url, &format!("{NOT_MERGED}: {e}")).await
            }
            (_, Some(e)) => self.wait(Some(format!("{NOT_MERGED}: {e}"))).await,
            (_, None) => {
                let why = "merged, but GitHub reports no merge commit yet";
                self.wait(Some(why.to_owned())).await
            }
        }
    }

    pub(super) fn said(&self, start: &str) -> bool {
        let reason = self.row.reason.as_deref();
        reason.is_some_and(|reason| reason.starts_with(start))
    }

    async fn closed(&self, url: &str) -> Result<BatchEnd, PersistError> {
        if self.said(CLOSED) {
            let why = format!("{CLOSED} without a merge: {url}");
            return self.given_up(why).await;
        }
        let why = format!("{CLOSED}; its fixes are dropped if it is still closed at the next look");
        self.wait(Some(why)).await
    }

    async fn leave_open(&self, url: &str, why: &str) -> Result<BatchEnd, PersistError> {
        let reason = format!("{why}. The pull request stays open: {url}");
        if self.held() {
            self.note(Some(reason)).await?;
            return Ok(BatchEnd::Waiting);
        }
        self.advance(BatchUpdate {
            to: batch_states::REFUSED,
            from: &[batch_states::GATING],
            reason: Some(reason.clone()),
            ..BatchUpdate::default()
        })
        .await?;
        log_left_open(self.row.id, url, why);
        let (runner, root) = (&self.ctx.runner, &self.ctx.repo.root);
        pull::comment(runner, root, url, &left_open_comment(why)).await;
        self.tell(batch_states::REFUSED, &reason).await;
        Ok(BatchEnd::Held)
    }

    pub(super) async fn given_up(&self, reason: String) -> Result<BatchEnd, PersistError> {
        let web = self.ctx.persist.web();
        let lost: Vec<Lost> = web
            .wright_fix_batch_fixes(self.row.id)
            .await?
            .into_iter()
            .map(|fix| Lost {
                fix,
                rebuild: false,
                reason: reason.clone(),
            })
            .collect();
        self.drop_fixes(&lost).await?;
        self.advance(BatchUpdate {
            to: batch_states::REFUSED,
            from: FOLLOWED,
            reason: Some(reason),
            pull_ended: true,
            ..BatchUpdate::default()
        })
        .await?;
        Ok(BatchEnd::Held)
    }

    async fn merged(&self, pull: &Pull, merge_sha: String) -> Result<BatchEnd, PersistError> {
        let (runner, root) = (&self.ctx.runner, &self.ctx.repo.root);
        let moved = land::moved_note(runner, root, self.row.base_sha.as_deref(), &merge_sha).await;
        let note = Some(moved.unwrap_or_else(|| "its pull request was merged".to_owned()));
        let end = self.finish(Landed { merge_sha, note }).await?;
        if let Some(sha) = &self.row.pushed_sha
            && let Err(e) = worktree::delete_remote(runner, root, &pull.head_ref_name, sha).await
        {
            tracing::warn!(error = %e, batch = self.row.id, "wright repair: the merged branch could not be deleted on the remote");
        }
        Ok(end)
    }
}

#[cfg(test)]
#[path = "batch_pull_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "batch_pull_crash_tests.rs"]
mod crash_tests;
