use std::path::{Path, PathBuf};

use super::runner::{Cmd, CommandRunner, Program, StepError, git, output};

pub(crate) const REMOTE: &str = "origin";
pub(crate) const MAIN: &str = "main";
pub(crate) const MAIN_TRACKING: &str = "refs/remotes/origin/main";
const MAIN_REFSPEC: &str = "+refs/heads/main:refs/remotes/origin/main";
const BATCH_DIR: &str = "wright-fixes";
pub(crate) const BATCH_BRANCH: &str = "wright/fixes";
const HELD_PREFIX: &str = "wright/held-";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RepoLayout {
    pub(crate) root: PathBuf,
    pub(crate) hooks: PathBuf,
}

impl RepoLayout {
    pub(crate) fn worktrees(&self) -> PathBuf {
        self.root.join(".claude").join("worktrees")
    }

    pub(crate) fn hooks_config(&self) -> String {
        format!("core.hooksPath={}", self.hooks.display())
    }

    pub(crate) async fn discover<R: CommandRunner>(
        runner: &R,
        cwd: &Path,
    ) -> Result<Self, StepError> {
        let common = git(
            runner,
            cwd,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .await?;
        let common = PathBuf::from(common);
        let root = common
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| StepError {
                step: "locate the repository root".to_owned(),
                code: None,
                detail: format!("{} has no parent directory", common.display()),
            })?;
        let configured = output(
            runner,
            &Cmd::new(Program::Git, &root, &["config", "--get", "core.hooksPath"]),
        )
        .await?;
        let hooks = match configured.stdout.trim() {
            "" => common.join("hooks"),
            path => root.join(path),
        };
        Ok(Self { root, hooks })
    }

    pub(crate) fn batch_dir(&self) -> PathBuf {
        self.worktrees().join(BATCH_DIR)
    }
}

pub(crate) async fn fetch_main<R: CommandRunner>(
    runner: &R,
    cwd: &Path,
) -> Result<String, StepError> {
    git(runner, cwd, &["fetch", "--quiet", REMOTE, MAIN_REFSPEC]).await?;
    git(runner, cwd, &["rev-parse", MAIN_TRACKING]).await
}

pub(crate) async fn follow_main<R: CommandRunner>(
    runner: &R,
    repo: &RepoLayout,
    path: &Path,
) -> Result<String, StepError> {
    fetch_main(runner, &repo.root).await?;
    let cmd = Cmd::new(
        Program::Git,
        path,
        &["merge", "--ff-only", "--quiet", MAIN_TRACKING],
    );
    let _ = output(runner, &cmd).await;
    git(runner, path, &["rev-parse", "HEAD"]).await
}

async fn branch_exists<R: CommandRunner>(
    runner: &R,
    cwd: &Path,
    branch: &str,
) -> Result<bool, StepError> {
    let reference = format!("refs/heads/{branch}");
    let out = output(
        runner,
        &Cmd::new(
            Program::Git,
            cwd,
            &["rev-parse", "--verify", "--quiet", &reference],
        ),
    )
    .await?;
    Ok(out.ok())
}

pub(crate) fn is_repair_branch(first: &str, branch: &str) -> bool {
    branch == first
        || branch
            .strip_prefix(first)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

pub(crate) fn in_shared_use(branch: &str) -> bool {
    is_repair_branch(BATCH_BRANCH, branch)
}

fn same_path(listed: &str, path: &Path) -> bool {
    let listed = Path::new(listed);
    listed == path
        || matches!(
            (listed.canonicalize(), path.canonicalize()),
            (Ok(a), Ok(b)) if a == b
        )
}

fn listed_at(porcelain: &str, path: &Path) -> bool {
    porcelain.split("\n\n").any(|block| {
        block
            .lines()
            .find_map(|line| line.strip_prefix("worktree "))
            .is_some_and(|at| same_path(at, path))
    })
}

pub(crate) fn is_dated_batch_dir(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(BATCH_DIR))
        .is_some_and(|rest| rest.starts_with('-'))
}

pub(crate) fn listed_as_ours(porcelain: &str, path: &Path, first_branch: &str) -> bool {
    porcelain.split("\n\n").any(|block| {
        let mut at = None;
        let mut branch = None;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                at = Some(p);
            } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
                branch = Some(b);
            }
        }
        at.is_some_and(|at| same_path(at, path))
            && branch.is_some_and(|b| is_repair_branch(first_branch, b))
    })
}

pub(crate) async fn open_batch<R: CommandRunner>(
    runner: &R,
    repo: &RepoLayout,
    path: &Path,
    first_branch: &str,
    branch: &str,
) -> Result<String, String> {
    let step = |what: &'static str| move |e: StepError| format!("{what}: {e}");
    git(runner, &repo.root, &["worktree", "prune"])
        .await
        .map_err(step("could not prune worktrees"))?;
    let list = git(runner, &repo.root, &["worktree", "list", "--porcelain"])
        .await
        .map_err(step("could not list worktrees"))?;
    if !listed_as_ours(&list, path, first_branch) {
        if listed_at(&list, path) && !is_dated_batch_dir(path) {
            switch_batch(runner, repo, path, branch).await?;
        } else {
            create_batch(runner, repo, path, branch).await?;
        }
    }
    git(runner, path, &["rev-parse", "HEAD"])
        .await
        .map_err(step("could not read the batch head"))
}

async fn switch_batch<R: CommandRunner>(
    runner: &R,
    repo: &RepoLayout,
    path: &Path,
    branch: &str,
) -> Result<(), String> {
    restore(runner, path, "HEAD")
        .await
        .map_err(|e| format!("could not clean the shared batch worktree: {e}"))?;
    let base = fetch_main(runner, &repo.root)
        .await
        .map_err(|e| format!("could not read origin/main: {e}"))?;
    let exists = branch_exists(runner, &repo.root, branch)
        .await
        .map_err(|e| e.to_string())?;
    let args: Vec<&str> = if exists {
        vec!["checkout", "--quiet", branch]
    } else {
        vec!["checkout", "--quiet", "-b", branch, &base]
    };
    git(runner, path, &args)
        .await
        .map(|_| ())
        .map_err(|e| format!("could not switch the shared batch worktree: {e}"))
}

async fn create_batch<R: CommandRunner>(
    runner: &R,
    repo: &RepoLayout,
    path: &Path,
    branch: &str,
) -> Result<(), String> {
    if path.exists() {
        return Err(format!(
            "{} already exists and is not this batch's; it was left alone",
            path.display()
        ));
    }
    let base = fetch_main(runner, &repo.root)
        .await
        .map_err(|e| format!("could not read origin/main: {e}"))?;
    let exists = branch_exists(runner, &repo.root, branch)
        .await
        .map_err(|e| e.to_string())?;
    let shown = path.display().to_string();
    let args: Vec<&str> = if exists {
        vec!["worktree", "add", "--quiet", &shown, branch]
    } else {
        vec!["worktree", "add", "--quiet", "-b", branch, &shown, &base]
    };
    git(runner, &repo.root, &args)
        .await
        .map(|_| ())
        .map_err(|e| format!("could not create the worktree: {e}"))
}

pub(crate) async fn restore<R: CommandRunner>(
    runner: &R,
    worktree: &Path,
    to: &str,
) -> Result<(), StepError> {
    git(runner, worktree, &["reset", "--quiet", "--hard", to]).await?;
    git(runner, worktree, &["clean", "--quiet", "-fd"])
        .await
        .map(|_| ())
}

pub(crate) async fn restore_if_ours<R: CommandRunner>(
    runner: &R,
    repo: &RepoLayout,
    path: &Path,
    first_branch: &str,
    to: &str,
) -> Result<bool, StepError> {
    let list = git(runner, &repo.root, &["worktree", "list", "--porcelain"]).await?;
    if !listed_as_ours(&list, path, first_branch) {
        return Ok(false);
    }
    restore(runner, path, to).await.map(|()| true)
}

pub(crate) async fn close<R: CommandRunner>(
    runner: &R,
    repo: &RepoLayout,
    path: &Path,
    first_branch: &str,
) -> Result<bool, StepError> {
    let list = git(runner, &repo.root, &["worktree", "list", "--porcelain"]).await?;
    if !listed_as_ours(&list, path, first_branch) {
        return Ok(false);
    }
    let shown = path.display().to_string();
    git(
        runner,
        &repo.root,
        &["worktree", "remove", "--force", &shown],
    )
    .await?;
    Ok(true)
}

async fn release<R: CommandRunner>(
    runner: &R,
    repo: &RepoLayout,
    path: &Path,
    first_branch: &str,
) -> Result<bool, StepError> {
    let list = git(runner, &repo.root, &["worktree", "list", "--porcelain"]).await?;
    if !listed_as_ours(&list, path, first_branch) {
        return Ok(false);
    }
    restore(runner, path, "HEAD").await?;
    let main = fetch_main(runner, &repo.root).await?;
    git(runner, path, &["checkout", "--quiet", "--detach", &main]).await?;
    Ok(true)
}

pub(crate) async fn remove_batch<R: CommandRunner>(
    runner: &R,
    repo: &RepoLayout,
    path: &Path,
    branches: &[String],
) -> Result<(), StepError> {
    let Some(first) = branches.first() else {
        return Ok(());
    };
    if is_dated_batch_dir(path) {
        close(runner, repo, path, first).await?;
    } else {
        release(runner, repo, path, first).await?;
    }
    for branch in branches {
        delete_branch(runner, &repo.root, branch).await?;
    }
    Ok(())
}

pub(crate) async fn delete_remote<R: CommandRunner>(
    runner: &R,
    root: &Path,
    branch: &str,
    sha: &str,
) -> Result<(), StepError> {
    let reference = format!("refs/heads/{branch}");
    let listed = git(runner, root, &["ls-remote", REMOTE, &reference]).await?;
    if listed.split_whitespace().next() == Some(sha) {
        let push = [
            "push",
            "--no-verify",
            "--quiet",
            REMOTE,
            "--delete",
            &reference,
        ];
        output(runner, &Cmd::new(Program::Git, root, &push)).await?;
    }
    Ok(())
}

async fn delete_branch<R: CommandRunner>(
    runner: &R,
    root: &Path,
    branch: &str,
) -> Result<(), StepError> {
    let reference = format!("refs/heads/{branch}");
    let verify = ["rev-parse", "--verify", "--quiet", reference.as_str()];
    let local = output(runner, &Cmd::new(Program::Git, root, &verify)).await?;
    if local.ok() {
        delete_remote(runner, root, branch, local.stdout.trim()).await?;
    }
    let delete = ["branch", "--quiet", "-D", branch];
    output(runner, &Cmd::new(Program::Git, root, &delete)).await?;
    Ok(())
}

pub(crate) fn pushed_name(batch: i64, branch: &str) -> String {
    match branch.strip_prefix(&format!("{HELD_PREFIX}{batch}")) {
        Some(suffix) => format!("{BATCH_BRANCH}{suffix}"),
        None => branch.to_owned(),
    }
}

async fn park_one<R: CommandRunner>(
    runner: &R,
    root: &Path,
    branch: &str,
    held: &str,
) -> Result<(), StepError> {
    if branch_exists(runner, root, held).await? || !branch_exists(runner, root, branch).await? {
        return Ok(());
    }
    let renamed = git(runner, root, &["branch", "--quiet", "-m", branch, held]).await;
    match renamed {
        Err(e) if !branch_exists(runner, root, held).await? => Err(e),
        _ => Ok(()),
    }
}

pub(crate) async fn park_held<R: CommandRunner>(
    runner: &R,
    repo: &RepoLayout,
    batch: i64,
    branches: &[String],
) -> Result<Vec<String>, StepError> {
    let mut parked = Vec::with_capacity(branches.len());
    for branch in branches {
        if !is_repair_branch(BATCH_BRANCH, branch) {
            parked.push(branch.clone());
            continue;
        }
        let suffix = branch.strip_prefix(BATCH_BRANCH).unwrap_or_default();
        let held = format!("{HELD_PREFIX}{batch}{suffix}");
        park_one(runner, &repo.root, branch, &held).await?;
        parked.push(held);
    }
    Ok(parked)
}
