use std::path::Path;
use std::time::Instant;

use super::*;
use crate::launch::fleet::commit_tests::scratch_repo;

async fn said(repo: &str, args: &[&str]) -> anyhow::Result<String> {
    text(git(repo, args, None).await).ok_or_else(|| anyhow::anyhow!("git {args:?}"))
}

async fn ready(repo: &str, head: &str) -> anyhow::Result<Ready> {
    let tree = said(repo, &["rev-parse", "HEAD^{tree}"]).await?;
    Ready::prepare(repo, "main", (head, &tree), "a message")
        .await
        .map_err(anyhow::Error::msg)
}

async fn is_unlocked(lock: &Path) -> anyhow::Result<()> {
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(10) {
        if !lock.exists() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    anyhow::bail!("{} is still there", lock.display())
}

#[tokio::test]
async fn a_commit_made_ready_is_in_the_branch_only_once_it_lands() -> anyhow::Result<()> {
    let (_dir, repo) = scratch_repo().await?;
    let head = said(&repo, &["rev-parse", "main"]).await?;
    let ready = ready(&repo, &head).await?;
    let sha = ready.sha.clone();
    assert_eq!(said(&repo, &["rev-parse", "main"]).await?, head);
    let landed = ready.land(&repo).await.map_err(anyhow::Error::msg)?;
    assert_eq!(landed, sha);
    assert_eq!(said(&repo, &["rev-parse", "main"]).await?, sha);
    Ok(())
}

#[tokio::test]
async fn a_commit_given_up_leaves_the_branch_free_for_the_next_one() -> anyhow::Result<()> {
    let (dir, repo) = scratch_repo().await?;
    let head = said(&repo, &["rev-parse", "main"]).await?;
    drop(ready(&repo, &head).await?);
    is_unlocked(&dir.path().join(".git/refs/heads/main.lock")).await?;
    assert_eq!(said(&repo, &["rev-parse", "main"]).await?, head);
    let next = ready(&repo, &head).await?;
    assert!(next.land(&repo).await.is_ok());
    Ok(())
}

#[tokio::test]
async fn a_branch_that_has_moved_is_told_before_the_commit_is_ready() -> anyhow::Result<()> {
    let (_dir, repo) = scratch_repo().await?;
    let head = said(&repo, &["rev-parse", "main"]).await?;
    said(&repo, &["commit", "--allow-empty", "-m", "other"]).await?;
    let Err(why) = ready(&repo, &head).await else {
        anyhow::bail!("a commit on a stale head was made ready");
    };
    assert!(why.to_string().contains("the branch moved"), "{why}");
    Ok(())
}
