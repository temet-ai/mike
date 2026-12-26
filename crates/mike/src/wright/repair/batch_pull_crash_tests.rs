use crate::store::persistence::web_repo::WebPersist as _;

use super::super::batch_land::BatchEnd;
use super::super::fixtures_tests::{Bench, Checks, FIXED, Github, WritesFiles, sh};
use super::super::worktree::BATCH_BRANCH;
use super::super::{batch_states, states, tick};
use crate::store::persistence::wright::FixBatchRow;

async fn closed_day(change: impl FnOnce(&mut Github)) -> anyhow::Result<(Bench, i64, i64)> {
    let engineer = WritesFiles::new(&[])
        .then(&[("src/calc.sh", FIXED)])
        .then(&[("src/b.txt", "two\n")]);
    let bench = Bench::boot(engineer).await?;
    let (_, finding) = bench.defect().await?;
    tick(&bench.ctx, true, true).await?;
    let batch = bench.only_batch().await?.id;
    bench.backdate(batch).await?;
    bench.ctx.runner.set_github(change);
    Ok((bench, finding, batch))
}

async fn row(bench: &Bench, id: i64) -> anyhow::Result<FixBatchRow> {
    let mut rows = bench.batches().await?;
    rows.retain(|row| row.id == id);
    rows.pop().ok_or_else(|| anyhow::anyhow!("no batch {id}"))
}

async fn ticked(bench: &Bench) -> anyhow::Result<Vec<(i64, BatchEnd)>> {
    Ok(tick(&bench.ctx, true, true).await?.batches)
}

async fn first_day_lands(bench: &Bench, first: i64, todays: i64) -> anyhow::Result<i64> {
    let runner = &bench.ctx.runner;
    runner.set_github(|github| github.checks = Checks::Passed);
    assert_eq!(ticked(bench).await?, vec![(first, BatchEnd::Landed)]);
    let second = bench.repair_of(todays).await?;
    assert_eq!(second.state, states::BATCHED, "{:?}", second.reason);
    let head = sh(&bench.batch_dir(), &["rev-parse", "HEAD"])?;
    assert_eq!(Some(head), second.commit_sha, "today's fix is still there");
    Ok(second.batch_id.unwrap_or_default())
}

async fn both_days_land(bench: &Bench, first: i64, findings: [i64; 2]) -> anyhow::Result<()> {
    let today = first_day_lands(bench, first, findings[1]).await?;
    let web = bench.ctx.persist.web();
    web.close_wright_fix_batch_now(today).await?;
    assert_eq!(ticked(bench).await?, vec![]);
    assert_eq!(ticked(bench).await?, vec![(today, BatchEnd::Landed)]);
    for finding in findings {
        assert_eq!(bench.repair_of(finding).await?.state, states::LANDED);
    }
    assert_eq!(bench.scratch.on_main("src/calc.sh")?, FIXED.trim_end());
    assert_eq!(bench.scratch.on_main("src/b.txt")?, "two");
    Ok(())
}

#[tokio::test]
async fn today_does_not_start_on_a_branch_that_could_not_be_moved_aside() -> anyhow::Result<()> {
    let (bench, first, batch) = closed_day(|github| {
        github.checks = Checks::Running;
        github.locks_branch = true;
    })
    .await?;
    let (_, second) = bench.defect_in("src/b.txt").await?;
    assert_eq!(ticked(&bench).await?, vec![]);
    assert_eq!(row(&bench, batch).await?.branches, vec![BATCH_BRANCH]);
    assert_eq!(bench.batches().await?.len(), 1, "today waits");
    std::fs::remove_file(bench.scratch.branch_lock())?;
    let runner = &bench.ctx.runner;
    runner.set_github(|github| github.locks_branch = false);
    assert_eq!(ticked(&bench).await?, vec![]);
    let aside = format!("wright/held-{batch}");
    assert_eq!(row(&bench, batch).await?.branches, vec![aside]);
    both_days_land(&bench, batch, [first, second]).await?;
    bench.cleanup().await
}

#[tokio::test]
async fn a_branch_moved_aside_before_a_crash_is_known_and_todays_is_left_alone()
-> anyhow::Result<()> {
    let (bench, first, batch) = closed_day(|github| github.checks = Checks::Running).await?;
    let (_, second) = bench.defect_in("src/b.txt").await?;
    assert_eq!(ticked(&bench).await?, vec![]);
    assert_eq!(bench.repair_of(second).await?.state, states::BATCHED);
    sqlx::query("UPDATE wright.fix_batches SET branch = $2, branches = ARRAY[$2] WHERE id = $1")
        .bind(batch)
        .bind(BATCH_BRANCH)
        .execute(bench.ctx.persist.pool())
        .await?;
    both_days_land(&bench, batch, [first, second]).await?;
    bench.cleanup().await
}

#[tokio::test]
async fn a_local_branch_that_is_gone_does_not_stop_the_merge() -> anyhow::Result<()> {
    let (bench, finding, batch) = closed_day(|_| {}).await?;
    assert_eq!(ticked(&bench).await?, vec![]);
    let aside = format!("wright/held-{batch}");
    sh(&bench.ctx.repo.root, &["branch", "-D", &aside])?;
    assert_eq!(ticked(&bench).await?, vec![(batch, BatchEnd::Landed)]);
    assert_eq!(bench.repair_of(finding).await?.state, states::LANDED);
    bench.cleanup().await
}

#[tokio::test]
async fn a_pull_request_that_could_not_be_opened_is_tried_again() -> anyhow::Result<()> {
    let (bench, _, batch) = closed_day(|github| github.refuses_create = true).await?;
    assert_eq!(ticked(&bench).await?, vec![(batch, BatchEnd::Interrupted)]);
    let waiting = row(&bench, batch).await?;
    assert_eq!(waiting.state, batch_states::GATING);
    assert!(waiting.reason.unwrap_or_default().contains("HTTP 502"));
    bench.scratch.move_main("docs/peer.md")?;
    std::fs::remove_dir_all(bench.batch_dir())?;
    let runner = &bench.ctx.runner;
    runner.set_github(|github| github.refuses_create = false);
    assert_eq!(ticked(&bench).await?, vec![]);
    assert_eq!(bench.scratch.gate_log().lines().count(), 1, "one push");
    assert_eq!(ticked(&bench).await?, vec![(batch, BatchEnd::Landed)]);
    bench.cleanup().await
}

async fn hours_pass(bench: &Bench, batch: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE wright.fix_batches SET closed_at = closed_at - interval '7 hours',
                updated_at = updated_at - interval '7 hours' WHERE id = $1",
    )
    .bind(batch)
    .execute(bench.ctx.persist.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_pull_request_that_cannot_be_opened_for_hours_is_said_and_still_opened_later()
-> anyhow::Result<()> {
    let (bench, finding, batch) = closed_day(|github| github.refuses_create = true).await?;
    let operator = bench.operator_session().await?;
    assert_eq!(ticked(&bench).await?, vec![(batch, BatchEnd::Interrupted)]);
    hours_pass(&bench, batch).await?;
    assert_eq!(ticked(&bench).await?, vec![(batch, BatchEnd::Held)]);
    let held = row(&bench, batch).await?;
    assert_eq!(held.state, batch_states::FAILED);
    assert_eq!(held.branches, vec![format!("wright/held-{batch}")]);
    hours_pass(&bench, batch).await?;
    assert_eq!(ticked(&bench).await?, vec![]);
    assert_eq!(bench.mail_to(operator).await?.len(), 1, "said once");

    let runner = &bench.ctx.runner;
    runner.set_github(|github| github.refuses_create = false);
    hours_pass(&bench, batch).await?;
    assert_eq!(ticked(&bench).await?, vec![]);
    assert_eq!(row(&bench, batch).await?.state, batch_states::GATING);
    assert_eq!(runner.prs().len(), 1);
    assert_eq!(ticked(&bench).await?, vec![(batch, BatchEnd::Landed)]);
    assert_eq!(bench.repair_of(finding).await?.state, states::LANDED);
    bench.cleanup().await
}

#[tokio::test]
async fn a_held_batch_whose_branch_is_gone_leaves_todays_worktree_alone() -> anyhow::Result<()> {
    let (bench, _, batch) = closed_day(|github| github.refuses_create = true).await?;
    ticked(&bench).await?;
    hours_pass(&bench, batch).await?;
    let (_, second) = bench.defect_in("src/b.txt").await?;
    assert_eq!(ticked(&bench).await?, vec![(batch, BatchEnd::Held)]);
    let today = bench.repair_of(second).await?;
    assert_eq!(today.state, states::BATCHED, "{:?}", today.reason);
    let gone = format!(":refs/heads/{BATCH_BRANCH}");
    sh(
        &bench.ctx.repo.root,
        &["push", "--quiet", "--no-verify", "origin", &gone],
    )?;
    hours_pass(&bench, batch).await?;
    assert_eq!(ticked(&bench).await?, vec![(batch, BatchEnd::Held)]);
    hours_pass(&bench, batch).await?;
    assert_eq!(ticked(&bench).await?, vec![], "it is not followed any more");
    assert_eq!(
        Some(sh(&bench.batch_dir(), &["rev-parse", "HEAD"])?),
        today.commit_sha
    );
    bench.cleanup().await
}

#[tokio::test]
async fn a_pull_request_whose_answer_was_lost_is_found_again() -> anyhow::Result<()> {
    let (bench, _, batch) = closed_day(|github| github.loses_answer = true).await?;
    assert_eq!(ticked(&bench).await?, vec![(batch, BatchEnd::Interrupted)]);
    bench.scratch.move_main("docs/peer.md")?;
    assert_eq!(ticked(&bench).await?, vec![]);
    assert_eq!(bench.ctx.runner.prs().len(), 1);
    assert_eq!(ticked(&bench).await?, vec![(batch, BatchEnd::Landed)]);
    bench.cleanup().await
}

#[tokio::test]
async fn a_pull_request_that_cannot_be_read_is_said_after_six_hours() -> anyhow::Result<()> {
    let (bench, _, batch) = closed_day(|github| github.unreadable = true).await?;
    assert_eq!(ticked(&bench).await?, vec![]);
    assert_eq!(ticked(&bench).await?, vec![]);
    let reason = row(&bench, batch).await?.reason.unwrap_or_default();
    assert!(reason.contains("HTTP 401"), "{reason}");
    hours_pass(&bench, batch).await?;
    assert_eq!(ticked(&bench).await?, vec![(batch, BatchEnd::Held)]);
    assert_eq!(row(&bench, batch).await?.state, batch_states::REFUSED);
    bench.cleanup().await
}

#[tokio::test]
async fn a_batch_landed_by_the_operator_and_refused_is_followed_the_same_day() -> anyhow::Result<()>
{
    let bench = Bench::boot(WritesFiles::new(&[("src/calc.sh", FIXED)])).await?;
    bench.defect().await?;
    tick(&bench.ctx, true, true).await?;
    let batch = bench.only_batch().await?.id;
    let web = bench.ctx.persist.web();
    web.close_wright_fix_batch_now(batch).await?;
    let runner = &bench.ctx.runner;
    runner.set_github(|github| github.checks = Checks::Failed);
    assert_eq!(ticked(&bench).await?, vec![]);
    assert_eq!(ticked(&bench).await?, vec![(batch, BatchEnd::Held)]);
    let refused_at = row(&bench, batch).await?.updated_at;
    assert_eq!(ticked(&bench).await?, vec![]);
    assert_eq!(row(&bench, batch).await?.updated_at, refused_at);
    bench.cleanup().await
}
