use super::kind_rows::{genuine_turn_row, judge_eligible, kind, kind_of, set_kind};
use super::test_rows::{HOUR, session};
use crate::session_state::kind::{KindRule, SessionKind};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::fixture::Fixture;

#[tokio::test]
async fn kind_rule_supersedes_sql_matches_rust() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let names: Vec<String> = KindRule::ALL
        .iter()
        .map(|r| r.as_str().to_owned())
        .collect();
    let rows: Vec<(String, Option<String>, bool)> = sqlx::query_as(
        "SELECT n, o, sessions.kind_rule_supersedes(n, o)
           FROM unnest($1::text[]) AS n
          CROSS JOIN (SELECT o FROM unnest($1::text[]) AS o UNION ALL SELECT NULL) olds",
    )
    .bind(&names)
    .fetch_all(fx.handle.pool())
    .await?;
    assert_eq!(rows.len(), KindRule::ALL.len() * (KindRule::ALL.len() + 1));
    for (new, old, sql) in rows {
        let (Some(new_rule), old_rule) =
            (KindRule::parse(&new), old.as_deref().map(KindRule::parse))
        else {
            anyhow::bail!("the database returned an unknown rule {new}");
        };
        let old_rule = match old_rule {
            Some(Some(rule)) => Some(rule),
            Some(None) => anyhow::bail!("the database returned an unknown rule {old:?}"),
            None => None,
        };
        assert_eq!(sql, new_rule.supersedes(old_rule), "{new} over {old:?}");
    }
    fx.db.cleanup().await
}

#[tokio::test]
async fn record_kinds_lower_rule_never_overwrites_higher() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let seat = session(pool, fx.sentinel, HOUR).await?;
    let probe = session(pool, fx.sentinel, HOUR).await?;
    let blank = session(pool, fx.sentinel, HOUR).await?;
    set_kind(pool, seat, "fleet_seat", "launch_seat").await?;
    set_kind(pool, probe, "print", "probe").await?;
    let written = PersistHandle::record_kinds(
        pool,
        &[
            (seat, SessionKind::Workflow, KindRule::Lane),
            (probe, SessionKind::Interactive, KindRule::ProbeRejected),
            (blank, SessionKind::Interactive, KindRule::Flow),
        ],
    )
    .await?;
    assert_eq!(written, 2);
    assert_eq!(
        kind_of(pool, seat).await?,
        kind("fleet_seat", "launch_seat")
    );
    assert_eq!(
        kind_of(pool, probe).await?,
        kind("interactive", "probe_rejected")
    );
    assert_eq!(kind_of(pool, blank).await?, kind("interactive", "flow"));
    fx.db.cleanup().await
}

#[tokio::test]
async fn turn_judge_eligibility_reads_kind_only() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let print = session(pool, fx.sentinel, HOUR).await?;
    let interactive = session(pool, fx.sentinel, HOUR).await?;
    let pending = session(pool, fx.sentinel, HOUR).await?;
    let unknown = session(pool, fx.sentinel, HOUR).await?;
    set_kind(pool, print, "print", "entrypoint_sdk").await?;
    set_kind(pool, interactive, "interactive", "entrypoint_cli").await?;
    set_kind(pool, unknown, "unknown", "none").await?;
    for id in [print, interactive, pending, unknown] {
        genuine_turn_row(pool, id, fx.sentinel).await?;
    }

    assert!(
        !judge_eligible(pool, print).await?,
        "a print kind is never judged"
    );
    assert!(
        judge_eligible(pool, interactive).await?,
        "an interactive kind is judged"
    );
    assert!(
        !judge_eligible(pool, pending).await?,
        "a session with no kind yet waits for the sweep"
    );
    assert!(
        judge_eligible(pool, unknown).await?,
        "an unknown kind reads as the operator class"
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn record_kinds_stage_cwd_passes_checks_and_replaces_legacy_class() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let stage = session(pool, fx.sentinel, HOUR).await?;
    set_kind(pool, stage, "interactive", "legacy_class").await?;
    let written =
        PersistHandle::record_kinds(pool, &[(stage, SessionKind::Stage, KindRule::StageCwd)])
            .await?;
    assert_eq!(written, 1);
    assert_eq!(kind_of(pool, stage).await?, kind("stage", "stage_cwd"));
    let rank: Option<i32> = sqlx::query_scalar("SELECT sessions.kind_rule_rank('stage_cwd')")
        .fetch_one(pool)
        .await?;
    assert_eq!(rank, Some(i32::from(KindRule::StageCwd.rank())));
    genuine_turn_row(pool, stage, fx.sentinel).await?;
    assert!(
        judge_eligible(pool, stage).await?,
        "a stage kind is judged as an interactive one was"
    );
    fx.db.cleanup().await
}
