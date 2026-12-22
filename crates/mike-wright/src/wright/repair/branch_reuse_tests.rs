use crate::store::persistence::wright_repo::WrightPersist as _;

use super::batch_land::BatchEnd;
use super::fixtures_tests::{Bench, sh};
use super::land::MAX_GATES;
use super::landing_tests::{three_batched, three_fixes};
use super::worktree::BATCH_BRANCH;
use super::{batch_states, tick};
use crate::store::persistence::wright::FixBatchRow;

fn local_sha(bench: &Bench, branch: &str) -> Option<String> {
    let reference = format!("refs/heads/{branch}");
    sh(
        &bench.ctx.repo.root,
        &["rev-parse", "--verify", "--quiet", &reference],
    )
    .ok()
}

fn push_to_remote(bench: &Bench, sha: &str, branch: &str) -> anyhow::Result<()> {
    let refspec = format!("{sha}:refs/heads/{branch}");
    sh(
        &bench.ctx.repo.root,
        &["push", "--quiet", "--no-verify", "origin", &refspec],
    )?;
    Ok(())
}

async fn batch(bench: &Bench, id: i64) -> anyhow::Result<FixBatchRow> {
    bench
        .ctx
        .persist
        .wright()
        .wright_fix_batch(id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("batch {id} vanished"))
}

#[tokio::test]
async fn a_landed_batch_deletes_its_branch_here_and_on_the_remote() -> anyhow::Result<()> {
    let bench = Bench::boot(three_fixes()).await?;
    three_batched(&bench).await?;
    let open = bench.only_batch().await?;
    assert_eq!(open.branch, BATCH_BRANCH);
    let batch_head = local_sha(&bench, BATCH_BRANCH);
    bench.backdate(open.id).await?;

    let report = tick(&bench.ctx, true, true).await?;
    assert_eq!(report.batches, vec![(open.id, BatchEnd::Landed)]);
    assert_eq!(bench.scratch.remote_branch(BATCH_BRANCH), None);
    let left = local_sha(&bench, BATCH_BRANCH);
    assert!(
        left.is_none() || left != batch_head,
        "the landed branch is gone here"
    );
    bench.cleanup().await
}

#[tokio::test]
async fn a_batch_pushes_past_names_another_batch_holds_and_leaves_them() -> anyhow::Result<()> {
    let bench = Bench::boot(three_fixes()).await?;
    three_batched(&bench).await?;
    let open = bench.only_batch().await?;
    let stale = bench.scratch.remote_main()?;
    push_to_remote(&bench, &stale, BATCH_BRANCH)?;
    push_to_remote(&bench, &stale, &format!("{BATCH_BRANCH}-2"))?;
    bench.backdate(open.id).await?;

    tick(&bench.ctx, true, true).await?;
    let landed = batch(&bench, open.id).await?;
    assert_eq!(landed.state, batch_states::LANDED, "{:?}", landed.reason);
    let third = format!("{BATCH_BRANCH}-3");
    assert_eq!(
        landed.branches,
        vec![BATCH_BRANCH.to_owned(), third.clone()]
    );
    assert_eq!(
        bench.scratch.remote_branch(BATCH_BRANCH).as_deref(),
        Some(stale.as_str())
    );
    assert_eq!(
        bench
            .scratch
            .remote_branch(&format!("{BATCH_BRANCH}-2"))
            .as_deref(),
        Some(stale.as_str())
    );
    assert_eq!(bench.scratch.remote_branch(&third), None);
    bench.cleanup().await
}

#[tokio::test]
async fn a_held_batch_moves_its_branch_aside_and_the_next_starts_from_main() -> anyhow::Result<()> {
    let bench = Bench::boot(three_fixes()).await?;
    three_batched(&bench).await?;
    let open = bench.only_batch().await?;
    bench.backdate(open.id).await?;
    if let Ok(mut moves) = bench.ctx.runner.move_main_on_create.lock() {
        *moves = u32::try_from(MAX_GATES)?;
    }

    let report = tick(&bench.ctx, true, true).await?;
    assert_eq!(report.batches, vec![(open.id, BatchEnd::Held)]);
    let held = batch(&bench, open.id).await?;
    assert_eq!(held.state, batch_states::FAILED);
    let parked = format!("wright/held-{}", open.id);
    assert_eq!(held.branches.first(), Some(&parked));
    let suffixed = format!("{parked}-");
    assert!(
        held.branches.len() > 1 && held.branches[1..].iter().all(|b| b.starts_with(&suffixed)),
        "{:?}",
        held.branches
    );
    assert_eq!(held.branches.last(), Some(&held.branch));
    assert!(
        local_sha(&bench, BATCH_BRANCH)
            .is_none_or(|sha| sha == bench.scratch.remote_main().unwrap_or_default())
    );
    assert!(
        local_sha(&bench, &held.branch).is_some(),
        "the held fixes are kept"
    );

    let next = bench.open_batch().await?;
    assert_eq!(next.branch, BATCH_BRANCH);
    let dir = bench.batch_dir();
    assert_eq!(
        sh(&dir, &["rev-parse", "--abbrev-ref", "HEAD"])?,
        BATCH_BRANCH
    );
    assert_eq!(
        sh(&dir, &["rev-parse", "HEAD"])?,
        bench.scratch.remote_main()?
    );
    bench.cleanup().await
}
