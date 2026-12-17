use super::test_rows::{HOUR, lease, lifecycle, session};
use crate::session_state::sweep::{PassOutcome, run_pass};
use crate::store::persistence::project_state::fixture::Fixture;

#[tokio::test]
async fn sweep_ends_quiet_unleased_session_only() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let quiet = session(pool, fx.sentinel, 30 * HOUR).await?;
    let leased = session(pool, fx.sentinel, 30 * HOUR).await?;
    lease(pool, leased, fx.sentinel, 60).await?;
    let recent = session(pool, fx.sentinel, 2 * HOUR).await?;

    let (lapsed, statements) = fx.handle.end_lapsed_sessions().await?;

    assert_eq!((lapsed, statements), (1, 1));
    assert_eq!(
        lifecycle(pool, quiet).await?,
        ("ended".to_owned(), Some("lapsed".to_owned()))
    );
    assert_eq!(lifecycle(pool, leased).await?.0, "open");
    assert_eq!(lifecycle(pool, recent).await?.0, "idle");
    assert_eq!(fx.handle.end_lapsed_sessions().await?, (0, 1));
    fx.db.cleanup().await
}

#[tokio::test]
async fn sweep_runs_on_one_of_two_lease_contenders() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let quiet = session(fx.handle.pool(), fx.sentinel, 30 * HOUR).await?;
    let other = fx.second_handle(fx.other_machine).await?;

    let first = run_pass(&fx.handle, None).await;
    let second = run_pass(&other, None).await;

    let outcomes = [first, second];
    let swept = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, PassOutcome::Swept(_)))
        .count();
    let held = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, PassOutcome::NotAdmitted(_)))
        .count();
    assert_eq!((swept, held), (1, 1), "{outcomes:?}");
    assert_eq!(
        lifecycle(fx.handle.pool(), quiet).await?,
        ("ended".to_owned(), Some("lapsed".to_owned()))
    );
    fx.db.cleanup().await
}
