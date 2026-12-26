use crate::store::persistence::web_repo::WebPersist as _;
use chrono::Utc;

use super::batch_land::{BatchEnd, Lander, Lost};
use super::batch_mail::tell_operator;
use super::land::Landed;
use super::port::RepairEngineer;
use super::pull::{self, Pull, PullState, Verdict};
use super::runner::{CommandRunner, StepError, git};
use super::worktree::{self, BATCH_BRANCH, is_repair_branch};
use super::{batch_states, land};
use crate::store::persistence::PersistError;
use crate::store::persistence::wright::BatchUpdate;

const FOLLOWED: &[&str] = &[
    batch_states::GATING,
    batch_states::REFUSED,
    batch_states::FAILED,
];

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
        self.move_aside().await?;
        let followed = match pull::read(&self.ctx.runner, &self.ctx.repo.root, url).await {
            Ok(pull) => match pull.state() {
                PullState::Merged(sha) => return self.merged(&pull, sha).await,
                PullState::Closed => return self.given_up(url).await,
                PullState::Open => self.open_pull(url, pull).await?,
            },
            Err(e) => Err(e),
        };
        match followed {
            Ok(end) => Ok(end),
            Err(e) => {
                log_unread(self.row.id, url, &e);
                self.note(None).await?;
                Ok(BatchEnd::Waiting)
            }
        }
    }

    pub(super) async fn move_aside(&mut self) -> Result<(), PersistError> {
        if !self
            .branches
            .iter()
            .any(|name| is_repair_branch(BATCH_BRANCH, name))
        {
            return Ok(());
        }
        self.branches = self.parked_branches().await;
        self.row.branch = self.current_branch().to_owned();
        self.advance(BatchUpdate {
            to: "",
            from: FOLLOWED,
            branch: Some(self.row.branch.clone()),
            branches: Some(self.branches.clone()),
            ..BatchUpdate::default()
        })
        .await
        .map(|_| ())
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

    fn held(&self) -> bool {
        self.row.state != batch_states::GATING
    }

    async fn open_pull(
        &self,
        url: &str,
        pull: Pull,
    ) -> Result<Result<BatchEnd, StepError>, PersistError> {
        let (runner, root) = (&self.ctx.runner, &self.ctx.repo.root);
        let pushed = match git(runner, root, &["rev-parse", &self.local_head()]).await {
            Ok(sha) => sha,
            Err(e) => return Ok(Err(e)),
        };
        let runs = match pull::runs_of(runner, root, &pushed).await {
            Ok(runs) => runs,
            Err(e) => return Ok(Err(e)),
        };
        match pull.verdict(runs, &pushed, Utc::now()) {
            Verdict::Waiting(why) => {
                self.note((!self.held()).then_some(why)).await?;
                Ok(Ok(BatchEnd::Waiting))
            }
            Verdict::Stuck(why) => self.leave_open(url, &why).await.map(Ok),
            Verdict::Passed => self.merge(url, &pushed).await,
        }
    }

    fn local_head(&self) -> String {
        format!("refs/heads/{}", self.row.branch)
    }

    async fn merge(
        &self,
        url: &str,
        pushed: &str,
    ) -> Result<Result<BatchEnd, StepError>, PersistError> {
        let (runner, root) = (&self.ctx.runner, &self.ctx.repo.root);
        let refused = pull::merge(runner, root, url, pushed).await.err();
        let now = match pull::read(runner, root, url).await {
            Ok(now) => now,
            Err(e) => return Ok(Err(e)),
        };
        match (now.state(), refused) {
            (PullState::Merged(sha), _) => self.merged(&now, sha).await.map(Ok),
            (_, Some(e)) => {
                let why = format!("GitHub refused the merge: {e}");
                self.leave_open(url, &why).await.map(Ok)
            }
            (_, None) => {
                self.note(Some(
                    "merged, but GitHub reports no merge commit yet".to_owned(),
                ))
                .await?;
                Ok(Ok(BatchEnd::Waiting))
            }
        }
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
        let state = batch_states::REFUSED;
        tell_operator(
            &self.ctx.persist,
            &self.row,
            state,
            &reason,
            &self.row.branch,
        )
        .await;
        Ok(BatchEnd::Held)
    }

    async fn given_up(&self, url: &str) -> Result<BatchEnd, PersistError> {
        let reason = format!("its pull request {url} was closed without a merge");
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
            ..BatchUpdate::default()
        })
        .await?;
        Ok(BatchEnd::Held)
    }

    async fn merged(&self, pull: &Pull, merge_sha: String) -> Result<BatchEnd, PersistError> {
        let (runner, root) = (&self.ctx.runner, &self.ctx.repo.root);
        let pushed = git(runner, root, &["rev-parse", &self.local_head()])
            .await
            .ok();
        let note = land::moved_note(runner, root, self.row.base_sha.as_deref(), &merge_sha).await;
        let end = self.finish(Landed { merge_sha, note }).await?;
        if let Some(sha) = pushed
            && let Err(e) = worktree::delete_remote(runner, root, &pull.head_ref_name, &sha).await
        {
            tracing::warn!(error = %e, batch = self.row.id, "wright repair: the merged branch could not be deleted on the remote");
        }
        Ok(end)
    }
}

#[cfg(test)]
#[path = "batch_pull_tests.rs"]
mod tests;
