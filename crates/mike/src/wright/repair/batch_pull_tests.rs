use super::super::batch_land::BatchEnd;
use super::super::fixtures_tests::{Bench, Checks, FIXED, Github, PrState, WritesFiles, sh};
use super::super::{batch_states, states, tick};
use crate::store::persistence::wright::FixBatchRow;

struct Published {
    bench: Bench,
    finding: i64,
    batch: i64,
    main: String,
}

async fn published(change: impl FnOnce(&mut Github)) -> anyhow::Result<Published> {
    let bench = Bench::boot(WritesFiles::new(&[("src/calc.sh", FIXED)])).await?;
    let (_, finding) = bench.defect().await?;
    tick(&bench.ctx, true, true).await?;
    let batch = bench.only_batch().await?.id;
    bench.backdate(batch).await?;
    bench.ctx.runner.set_github(change);
    let main = bench.scratch.remote_main()?;
    let report = tick(&bench.ctx, true, true).await?;
    assert!(report.batches.is_empty(), "{report:?}");
    assert_eq!(bench.ctx.runner.prs().len(), 1);
    Ok(Published {
        bench,
        finding,
        batch,
        main,
    })
}

impl Published {
    async fn row(&self) -> anyhow::Result<FixBatchRow> {
        let mut rows = self.bench.batches().await?;
        rows.retain(|row| row.id == self.batch);
        rows.pop().ok_or_else(|| anyhow::anyhow!("no batch"))
    }

    async fn ticked(&self) -> anyhow::Result<Vec<(i64, BatchEnd)>> {
        Ok(tick(&self.bench.ctx, true, true).await?.batches)
    }

    async fn ten_minutes_pass(&self) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE wright.fix_batches SET updated_at = updated_at - interval '11 minutes' WHERE id = $1",
        )
        .bind(self.batch)
        .execute(self.bench.ctx.persist.pool())
        .await?;
        Ok(())
    }

    fn commands(&self, start: &str) -> usize {
        let lines = self.bench.ctx.runner.programs();
        lines.iter().filter(|line| line.starts_with(start)).count()
    }

    async fn is_left_open(&self, why: &str) -> anyhow::Result<()> {
        let row = self.row().await?;
        assert_eq!(row.state, batch_states::REFUSED);
        let reason = row.reason.unwrap_or_default();
        assert!(reason.contains(why), "{reason}");
        assert!(
            reason.contains("https://scratch.invalid/pull/1"),
            "{reason}"
        );
        assert_eq!(self.bench.ctx.runner.prs()[0].state, PrState::Open);
        assert_eq!(self.bench.scratch.remote_main()?, self.main);
        let repair = self.bench.repair_of(self.finding).await?;
        assert_eq!(repair.state, states::BATCHED);
        Ok(())
    }
}

#[tokio::test]
async fn a_batch_is_not_merged_while_a_check_runs_and_is_once_it_passed() -> anyhow::Result<()> {
    let day = published(|github| github.checks = Checks::Running).await?;
    assert_eq!(day.ticked().await?, vec![]);
    let row = day.row().await?;
    assert_eq!(row.state, batch_states::GATING);
    assert_eq!(row.reason.as_deref(), Some("waiting for 1 of 2 checks"));
    assert_eq!(day.commands("gh pr merge"), 0);
    assert_eq!(day.bench.scratch.remote_main()?, day.main);

    let runner = &day.bench.ctx.runner;
    runner.set_github(|github| github.checks = Checks::Passed);
    assert_eq!(day.ticked().await?, vec![(day.batch, BatchEnd::Landed)]);
    assert_eq!(day.commands("gh pr merge"), 1);
    assert_eq!(
        day.bench.repair_of(day.finding).await?.state,
        states::LANDED
    );
    day.bench.cleanup().await
}

#[tokio::test]
async fn a_failed_check_leaves_the_pull_request_open_and_the_operator_is_told_once()
-> anyhow::Result<()> {
    let day = published(|github| github.checks = Checks::Failed).await?;
    let operator = day.bench.operator_session().await?;
    assert_eq!(day.ticked().await?, vec![(day.batch, BatchEnd::Held)]);
    day.is_left_open("these checks failed: Tests / units")
        .await?;
    day.ten_minutes_pass().await?;
    assert_eq!(day.ticked().await?, vec![]);
    day.is_left_open("these checks failed: Tests / units")
        .await?;
    assert_eq!(day.commands("gh pr merge"), 0);
    assert_eq!(day.commands("gh pr comment"), 1);
    let mail = day.bench.mail_to(operator).await?;
    assert_eq!(mail.len(), 1, "{mail:?}");
    assert!(mail[0].contains("Tests / units") && mail[0].contains("stays open"));
    day.bench.cleanup().await
}

#[tokio::test]
async fn a_pull_request_on_which_no_check_starts_stays_open() -> anyhow::Result<()> {
    let day = published(|github| {
        github.checks = Checks::Never;
        github.opened_minutes_ago = 29;
    })
    .await?;
    assert_eq!(day.ticked().await?, vec![]);
    assert_eq!(day.row().await?.state, batch_states::GATING);
    let runner = &day.bench.ctx.runner;
    runner.set_github(|github| github.opened_minutes_ago = 31);
    assert_eq!(day.ticked().await?, vec![(day.batch, BatchEnd::Held)]);
    day.is_left_open("no check has started within 30 minutes")
        .await?;
    day.bench.cleanup().await
}

#[tokio::test]
async fn a_conflict_and_a_refused_merge_leave_the_pull_request_open() -> anyhow::Result<()> {
    let conflict = published(|github| github.conflict = true).await?;
    assert_eq!(
        conflict.ticked().await?,
        vec![(conflict.batch, BatchEnd::Held)]
    );
    conflict.is_left_open("it conflicts with main").await?;
    conflict.bench.cleanup().await?;

    let refused = published(|github| github.refuses_merge = true).await?;
    assert_eq!(refused.ticked().await?, vec![], "it is tried once more");
    assert_eq!(refused.commands("gh pr comment"), 0);
    assert_eq!(
        refused.ticked().await?,
        vec![(refused.batch, BatchEnd::Held)]
    );
    refused.is_left_open("GitHub refused the merge").await?;
    refused.bench.cleanup().await
}

#[tokio::test]
async fn a_commit_that_is_not_wrights_is_never_merged_by_wright() -> anyhow::Result<()> {
    let day = published(|_| {}).await?;
    let bench = &day.bench;
    let root = &bench.ctx.repo.root;
    let pushed = bench.scratch.remote_branch(&bench.batch_branch());
    let pushed = pushed.ok_or_else(|| anyhow::anyhow!("nothing was pushed"))?;
    let tree = format!("{pushed}^{{tree}}");
    let other = sh(root, &["commit-tree", &tree, "-p", &pushed, "-m", "a peer"])?;
    let to = format!("{other}:refs/heads/{}", bench.batch_branch());
    sh(root, &["push", "--quiet", "--no-verify", "origin", &to])?;
    assert_eq!(day.ticked().await?, vec![(day.batch, BatchEnd::Held)]);
    day.is_left_open(&other).await?;
    assert_eq!(day.commands("gh pr merge"), 0);
    day.bench.cleanup().await
}

#[tokio::test]
async fn a_held_pull_request_is_followed_to_its_end() -> anyhow::Result<()> {
    let passed_later = published(|github| github.checks = Checks::Failed).await?;
    passed_later.ticked().await?;
    let runner = &passed_later.bench.ctx.runner;
    runner.set_github(|github| github.checks = Checks::Passed);
    assert_eq!(
        passed_later.ticked().await?,
        vec![],
        "looked at every 10 minutes"
    );
    passed_later.ten_minutes_pass().await?;
    let landed = vec![(passed_later.batch, BatchEnd::Landed)];
    assert_eq!(passed_later.ticked().await?, landed);
    passed_later.bench.cleanup().await?;

    let by_hand = published(|github| github.checks = Checks::Failed).await?;
    by_hand.ticked().await?;
    let merge = by_hand.bench.ctx.runner.merge_by_hand()?;
    by_hand.ten_minutes_pass().await?;
    let landed = vec![(by_hand.batch, BatchEnd::Landed)];
    assert_eq!(by_hand.ticked().await?, landed);
    let repair = by_hand.bench.repair_of(by_hand.finding).await?;
    assert_eq!(repair.state, states::LANDED);
    assert_eq!(repair.merge_sha, Some(merge));
    by_hand.bench.cleanup().await
}

impl Published {
    async fn only_fix_is_a_closed_issue(&self) -> anyhow::Result<()> {
        sqlx::query(
            "WITH r AS (UPDATE wright.repairs SET state = 'dropped', reason = 'test' WHERE batch_id = $1)
             INSERT INTO wright.followups (kind, title, body, state, issue_number, batch_id,
                                           batch_commit_sha, closed_at)
             VALUES ('hardening', 'only fix', 'body', 'fixed', 7, $1, 'abc', now())",
        )
        .bind(self.batch)
        .execute(self.bench.ctx.persist.pool())
        .await?;
        Ok(())
    }
}

#[tokio::test]
async fn a_closed_pull_request_of_a_closed_issue_is_not_followed_for_ever() -> anyhow::Result<()> {
    let day = published(|github| github.checks = Checks::Failed).await?;
    day.ticked().await?;
    day.only_fix_is_a_closed_issue().await?;
    day.bench.ctx.runner.end_pr(PrState::Closed);
    day.ten_minutes_pass().await?;
    assert_eq!(day.ticked().await?, vec![]);
    day.ten_minutes_pass().await?;
    assert_eq!(day.ticked().await?, vec![(day.batch, BatchEnd::Held)]);
    let looks = day.commands("gh pr view");
    day.ten_minutes_pass().await?;
    assert_eq!(day.ticked().await?, vec![]);
    assert_eq!(day.commands("gh pr view"), looks);
    day.bench.cleanup().await
}

#[tokio::test]
async fn a_held_batch_whose_issues_closed_with_a_merge_by_hand_is_landed() -> anyhow::Result<()> {
    let day = published(|github| github.checks = Checks::Failed).await?;
    day.ticked().await?;
    day.only_fix_is_a_closed_issue().await?;
    day.bench.ctx.runner.merge_by_hand()?;
    day.ten_minutes_pass().await?;
    assert_eq!(day.ticked().await?, vec![(day.batch, BatchEnd::Landed)]);
    let row = day.row().await?;
    assert_eq!(row.reason.as_deref(), Some("its pull request was merged"));
    day.bench.cleanup().await
}

#[tokio::test]
async fn a_closed_pull_request_drops_its_fixes_and_frees_the_problem() -> anyhow::Result<()> {
    let day = published(|_| {}).await?;
    let runner = &day.bench.ctx.runner;
    runner.set_github(|github| github.checks = Checks::Running);
    runner.end_pr(PrState::Closed);
    assert_eq!(day.ticked().await?, vec![]);
    runner.end_pr(PrState::Open);
    assert_eq!(day.ticked().await?, vec![], "closed and opened again");
    let repair = day.bench.repair_of(day.finding).await?;
    assert_eq!(repair.state, states::BATCHED);
    runner.end_pr(PrState::Closed);
    assert_eq!(day.ticked().await?, vec![]);
    assert_eq!(day.ticked().await?, vec![(day.batch, BatchEnd::Held)]);
    let repair = day.bench.repair_of(day.finding).await?;
    assert_eq!(repair.state, states::DROPPED);
    let reason = repair.reason.unwrap_or_default();
    assert!(reason.contains("closed without a merge"), "{reason}");
    assert_eq!(day.bench.scratch.remote_main()?, day.main);
    day.ten_minutes_pass().await?;
    assert_eq!(day.ticked().await?, vec![], "it is not followed any more");
    day.bench.cleanup().await
}
