use uuid::Uuid;

use super::context::FollowupContext;
use super::fakes_tests::{
    Env, FakeRunner, FakeSessions, QUIET_PROBE, REPO, ok, remote_fixer, spawned,
};
use super::handoff::Handoff;
use super::runner::Program;
use super::tick::tick;
use crate::store::persistence::web_repo::WebPersist as _;
use crate::store::persistence::wright::{FollowupLimits, FollowupLimitsPatch};

const DAYS: usize = 10;
const NEW_A_DAY: usize = 3;
const TICKS_A_DAY: usize = 4;

fn runner() -> FakeRunner {
    FakeRunner::new()
        .on(Program::Gh, "issue list", ok("[]"))
        .on_nth(Program::Gh, "issue create", |nth| {
            ok(&format!("https://github.com/{REPO}/issues/{}\n", 100 + nth))
        })
        .on(Program::Gh, "issue view", ok("{\"state\": \"OPEN\"}"))
        .on(Program::Ssh, "loadavg", ok(QUIET_PROBE))
        .on(Program::Ssh, "log", ok(""))
        .on_nth(Program::Ssh, "spawn", |_| ok(&spawned(Uuid::new_v4())))
}

async fn work_a_day(
    env: &Env,
    ctx: &FollowupContext<FakeRunner, FakeSessions>,
    limits: &FollowupLimits,
) -> anyhow::Result<(usize, i32)> {
    let mut filed = 0;
    let mut handed = 0;
    for _ in 0..TICKS_A_DAY {
        let report = tick(ctx, limits).await;
        let Some(filing) = &report.filed else {
            anyhow::bail!("filing failed: {report:?}");
        };
        anyhow::ensure!(filing.failed.is_empty(), "{:?}", filing.failed);
        filed += filing.filed.len();
        match &report.handoff {
            Some(Handoff::HandedOff { id, .. }) => {
                handed += 1;
                let closed = env
                    .persist
                    .web()
                    .mark_wright_followup_closed(*id, "fixed", "the fixer finished")
                    .await?;
                anyhow::ensure!(closed, "follow-up {id} was not handed off");
            }
            Some(Handoff::Capped) => {}
            other => anyhow::bail!("the hand-off stopped for another reason: {other:?}"),
        }
    }
    Ok((filed, handed))
}

async fn a_day_passes(env: &Env) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE wright.followups
            SET created_at = created_at - interval '24 hours',
                filed_at = filed_at - interval '24 hours',
                handed_off_at = handed_off_at - interval '24 hours',
                closed_at = closed_at - interval '24 hours',
                updated_at = updated_at - interval '24 hours'",
    )
    .execute(env.persist.pool())
    .await?;
    Ok(())
}

async fn waiting_too_long(env: &Env) -> anyhow::Result<Vec<i32>> {
    Ok(sqlx::query_scalar(
        "SELECT f.issue_number
           FROM wright.followups f
           JOIN wright.followups_for_fixer w ON w.id = f.id
           JOIN wright.checks c ON c.name = 'wright_followups'
          WHERE f.filed_at < now() - make_interval(
                    days => COALESCE((c.params->>'waiting_days')::int, 3))
          ORDER BY f.filed_at, f.id",
    )
    .fetch_all(env.persist.pool())
    .await?)
}

#[tokio::test]
async fn followups_week_leaves_no_filed_row_older_than_waiting_days() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let limits = env
        .limits(FollowupLimitsPatch {
            fixers: Some(vec![remote_fixer()]),
            fix_host: Some("infra".to_owned()),
            ..FollowupLimitsPatch::default()
        })
        .await?;
    assert_eq!((limits.daily_filed, limits.daily_handoffs), (3, 2));
    env.open_batch().await?;
    let ctx = env.ctx(runner(), FakeSessions { ended: None });
    for day in 1..=DAYS {
        for new in 1..=NEW_A_DAY {
            env.followup("hardening", &format!("part-{day}-{new}"))
                .await?;
        }
        let (filed, handed) = work_a_day(&env, &ctx, &limits).await?;
        assert!(filed > 0, "day {day} filed nothing");
        assert_eq!(handed, limits.daily_handoffs, "hand-offs on day {day}");
        a_day_passes(&env).await?;
        let late = waiting_too_long(&env).await?;
        assert!(
            late.is_empty(),
            "after day {day} these issues wait: {late:?}"
        );
    }
    env.db.cleanup().await
}
