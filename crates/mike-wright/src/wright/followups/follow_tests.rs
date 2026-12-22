use crate::store::persistence::wright_repo::WrightPersist as _;
use uuid::Uuid;

use super::fakes_tests::{Env, FakeRunner, FakeSessions, ok, remote_fixer};
use super::follow::{Followed, follow};
use super::runner::Program;
use crate::store::persistence::wright::FollowupLimitsPatch;

const OPEN: &str = r#"{"closedByPullRequestsReferences":[],"state":"OPEN","stateReason":""}"#;

fn closed_by_pr() -> String {
    serde_json::json!({
        "closedByPullRequestsReferences": [{"number": 301, "url": "https://github.com/temet-ai/mike/pull/301"}],
        "state": "CLOSED",
        "stateReason": "COMPLETED"
    })
    .to_string()
}

#[tokio::test]
async fn follow_closed_issue_marks_followup_fixed() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let limits = env.limits(FollowupLimitsPatch::default()).await?;
    let id = env.handed("launch", 60).await?;
    let runner = FakeRunner::new().on(Program::Gh, "issue view 60", ok(&closed_by_pr()));
    let ctx = env.ctx(runner, FakeSessions { ended: None });
    let report = follow(&ctx, &limits).await?;
    let [(followed_id, Followed::Fixed(how))] = report.followed.as_slice() else {
        anyhow::bail!("expected one fixed follow-up, got {report:?}");
    };
    assert_eq!(*followed_id, id);
    assert!(how.contains("#301"), "{how}");
    assert_eq!(env.state_of(id).await?.0, "fixed");
    env.db.cleanup().await
}

#[tokio::test]
async fn follow_issue_closed_not_planned_marks_followup_dropped() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let limits = env.limits(FollowupLimitsPatch::default()).await?;
    let id = env.handed("launch", 61).await?;
    let view =
        r#"{"closedByPullRequestsReferences":[],"state":"CLOSED","stateReason":"NOT_PLANNED"}"#;
    let runner = FakeRunner::new().on(Program::Gh, "issue view 61", ok(view));
    let ctx = env.ctx(runner, FakeSessions { ended: None });
    follow(&ctx, &limits).await?;
    assert_eq!(env.state_of(id).await?.0, "dropped");
    env.db.cleanup().await
}

#[tokio::test]
async fn follow_open_issue_with_live_fixer_leaves_it_handed_off() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let limits = env.limits(FollowupLimitsPatch::default()).await?;
    let id = env.handed("launch", 62).await?;
    let runner = FakeRunner::new().on(Program::Gh, "issue view 62", ok(OPEN));
    let ctx = env.ctx(runner, FakeSessions { ended: None });
    let report = follow(&ctx, &limits).await?;
    assert_eq!(report.followed, vec![(id, Followed::Working)]);
    assert_eq!(env.state_of(id).await?.0, "handed_off");
    env.db.cleanup().await
}

#[tokio::test]
async fn follow_filed_issue_closed_by_someone_else_marks_it_fixed_and_open_stays_filed()
-> anyhow::Result<()> {
    let env = Env::boot().await?;
    let limits = env.limits(FollowupLimitsPatch::default()).await?;
    let closed = env.filed("retro", 64).await?;
    let open = env.filed("reap", 65).await?;
    let runner = FakeRunner::new()
        .on(Program::Gh, "issue view 64", ok(&closed_by_pr()))
        .on(Program::Gh, "issue view 65", ok(OPEN));
    let ctx = env.ctx(runner, FakeSessions { ended: None });
    follow(&ctx, &limits).await?;
    assert_eq!(env.state_of(closed).await?.0, "fixed");
    assert_eq!(env.state_of(open).await?.0, "filed");
    env.db.cleanup().await
}

#[tokio::test]
async fn follow_root_cause_closes_its_issue_once_every_cause_it_split_into_is_closed()
-> anyhow::Result<()> {
    let env = Env::boot().await?;
    let limits = env.limits(FollowupLimitsPatch::default()).await?;
    let child = env.filed("reap", 66).await?;
    let finding: i64 = sqlx::query_scalar(
        "SELECT finding_id FROM wright.followup_findings WHERE followup_id = $1",
    )
    .bind(child)
    .fetch_one(env.persist.pool())
    .await?;
    let root = env
        .persist
        .wright()
        .record_wright_followup(&crate::store::persistence::wright::NewFollowup {
            kind: "root_cause",
            check_name: None,
            owning_part: None,
            title: "Find why launches die",
            body: "The fix keeps firing.",
            finding_id: finding,
            same_as: None,
        })
        .await?;
    anyhow::ensure!(
        env.persist
            .wright()
            .mark_wright_followup_filed(root, 67, "https://github.com/o/r/issues/67")
            .await?
    );
    let runner = FakeRunner::new()
        .on(Program::Gh, "issue view 66", ok(OPEN))
        .on(Program::Gh, "issue view 67", ok(OPEN))
        .on(Program::Gh, "issue close 67", ok(""));
    let ctx = env.ctx(runner, FakeSessions { ended: None });
    follow(&ctx, &limits).await?;
    assert_eq!(env.state_of(root).await?.0, "filed");
    anyhow::ensure!(
        env.persist
            .wright()
            .mark_wright_followup_closed(child, "fixed", "merged")
            .await?
    );
    follow(&ctx, &limits).await?;
    assert_eq!(env.state_of(root).await?.0, "fixed");
    let closes: Vec<String> = ctx
        .runner
        .calls()
        .iter()
        .map(|cmd| cmd.args.join(" "))
        .filter(|line| line.starts_with("issue close 67"))
        .collect();
    assert_eq!(closes.len(), 1, "{closes:?}");
    assert!(closes[0].contains("#66"), "{}", closes[0]);
    env.db.cleanup().await
}

#[tokio::test]
async fn follow_ended_fixer_returns_followup_then_stuck_after_max_attempts() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let limits = env
        .limits(FollowupLimitsPatch {
            max_attempts: Some(2),
            ..FollowupLimitsPatch::default()
        })
        .await?;
    let id = env.handed("launch", 63).await?;
    let runner = FakeRunner::new().on(Program::Gh, "issue view 63", ok(OPEN));
    let ended = Some("its launch closed".to_owned());
    let ctx = env.ctx(runner, FakeSessions { ended });
    follow(&ctx, &limits).await?;
    assert_eq!(env.state_of(id).await?, ("filed".to_owned(), 1, Some(63)));
    anyhow::ensure!(
        env.persist
            .wright()
            .mark_wright_followup_handed_off(id, Uuid::new_v4(), env.infra)
            .await?
    );
    let report = follow(&ctx, &limits).await?;
    let [(_, Followed::Returned { state, why })] = report.followed.as_slice() else {
        anyhow::bail!("expected one returned follow-up, got {report:?}");
    };
    assert_eq!(state, "stuck");
    assert_eq!(why, "its launch closed");
    assert_eq!(env.state_of(id).await?, ("stuck".to_owned(), 2, Some(63)));
    env.db.cleanup().await
}

fn log_with(followup: i64, sha: &str) -> String {
    format!(
        "\u{1e}{sha}\u{1f}Fix the ledger\n\nFixes #70\nWright-Followup: {followup}\n\u{1e}{other}\u{1f}Wright repair 1\n\nWright-Repair: 1",
        other = "b".repeat(40)
    )
}

fn remote_limits() -> FollowupLimitsPatch {
    FollowupLimitsPatch {
        fixers: Some(vec![remote_fixer()]),
        ..FollowupLimitsPatch::default()
    }
}

#[tokio::test]
async fn follow_ended_fixer_with_a_trailer_commit_marks_it_batched_and_does_not_return_it()
-> anyhow::Result<()> {
    let env = Env::boot().await?;
    let limits = env.limits(remote_limits()).await?;
    let batch = env.open_batch().await?;
    let id = env.handed("launch", 70).await?;
    let sha = "a".repeat(40);
    let runner = FakeRunner::new()
        .on(Program::Gh, "issue view 70", ok(OPEN))
        .on(Program::Ssh, "'log'", ok(&log_with(id, &sha)));
    let ended = Some("its launch closed".to_owned());
    let ctx = env.ctx(runner, FakeSessions { ended });

    let report = follow(&ctx, &limits).await?;
    assert_eq!(report.followed, vec![(id, Followed::Batched(sha.clone()))]);
    assert_eq!(
        env.state_of(id).await?,
        ("batched".to_owned(), 0, Some(70)),
        "no failed attempt is counted"
    );
    let row: (Option<i64>, Option<String>) =
        sqlx::query_as("SELECT batch_id, batch_commit_sha FROM wright.followups WHERE id = $1")
            .bind(id)
            .fetch_one(env.persist.pool())
            .await?;
    assert_eq!(row, (Some(batch.id), Some(sha)));
    let logs = ctx.runner.called(Program::Ssh, "'log'");
    assert!(
        logs[0].line().contains(&batch.worktree),
        "{:?}",
        logs[0].line()
    );
    assert!(logs[0].line().contains(&batch.branch));

    let again = follow(&ctx, &limits).await?;
    assert_eq!(again.followed, vec![(id, Followed::Working)]);
    assert_eq!(ctx.runner.called(Program::Ssh, "'log'").len(), 1);

    let closed = FakeRunner::new().on(Program::Gh, "issue view 70", ok(&closed_by_pr()));
    let ctx = env.ctx(closed, FakeSessions { ended: None });
    follow(&ctx, &limits).await?;
    assert_eq!(
        env.state_of(id).await?.0,
        "fixed",
        "the merge closes the issue"
    );
    env.db.cleanup().await
}

#[tokio::test]
async fn follow_live_fixer_that_committed_its_fix_is_batched_without_waiting_for_it_to_end()
-> anyhow::Result<()> {
    let env = Env::boot().await?;
    let limits = env.limits(remote_limits()).await?;
    let batch = env.open_batch().await?;
    let id = env.handed("launch", 72).await?;

    let not_yet = FakeRunner::new()
        .on(Program::Gh, "issue view 72", ok(OPEN))
        .on(
            Program::Ssh,
            "'log'",
            ok(&log_with(id + 1000, &"d".repeat(40))),
        );
    let ctx = env.ctx(not_yet, FakeSessions { ended: None });
    let report = follow(&ctx, &limits).await?;
    assert_eq!(report.followed, vec![(id, Followed::Working)]);
    assert_eq!(env.state_of(id).await?.0, "handed_off");

    let sha = "e".repeat(40);
    let committed = FakeRunner::new()
        .on(Program::Gh, "issue view 72", ok(OPEN))
        .on(Program::Ssh, "'log'", ok(&log_with(id, &sha)));
    let ctx = env.ctx(committed, FakeSessions { ended: None });
    let report = follow(&ctx, &limits).await?;
    assert_eq!(
        report.followed,
        vec![(id, Followed::Batched(sha.clone()))],
        "a fixer left open after its commit must not hold repairs and the next hand-off"
    );
    let row: (String, Option<i64>, Option<String>) = sqlx::query_as(
        "SELECT state, batch_id, batch_commit_sha FROM wright.followups WHERE id = $1",
    )
    .bind(id)
    .fetch_one(env.persist.pool())
    .await?;
    assert_eq!(row, ("batched".to_owned(), Some(batch.id), Some(sha)));
    env.db.cleanup().await
}

#[tokio::test]
async fn follow_ended_fixer_without_a_trailer_commit_is_returned() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let limits = env.limits(remote_limits()).await?;
    env.open_batch().await?;
    let id = env.handed("launch", 71).await?;
    let runner = FakeRunner::new()
        .on(Program::Gh, "issue view 71", ok(OPEN))
        .on(
            Program::Ssh,
            "'log'",
            ok(&log_with(id + 1000, &"c".repeat(40))),
        );
    let ended = Some("its launch closed".to_owned());
    let ctx = env.ctx(runner, FakeSessions { ended });
    let report = follow(&ctx, &limits).await?;
    assert!(matches!(
        report.followed.as_slice(),
        [(_, Followed::Returned { .. })]
    ));
    assert_eq!(env.state_of(id).await?.0, "filed");
    env.db.cleanup().await
}
