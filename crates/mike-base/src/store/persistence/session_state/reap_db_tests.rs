use super::test_rows::{lease, lifecycle, session};
use crate::session_state::EndReason;
use crate::store::persistence::project_state::fixture::Fixture;

#[tokio::test]
async fn reap_records_its_own_reason_not_released() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let dead_pid = session(pool, fx.sentinel, 60).await?;
    let lapsed = session(pool, fx.sentinel, 60).await?;
    lease(pool, dead_pid, fx.sentinel, 5).await?;
    lease(pool, lapsed, fx.sentinel, 5).await?;

    let outcome = fx
        .handle
        .reap_dead_registrations(&[
            (dead_pid, EndReason::ReapedDeadPid),
            (lapsed, EndReason::LeaseLapsed),
        ])
        .await?;

    assert_eq!(outcome.reaped, 2);
    assert_eq!(
        lifecycle(pool, dead_pid).await?,
        ("ended".to_owned(), Some("reaped_dead_pid".to_owned()))
    );
    assert_eq!(
        lifecycle(pool, lapsed).await?,
        ("ended".to_owned(), Some("lease_lapsed".to_owned()))
    );
    let released: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM workspace.session_registrations
          WHERE session_id = ANY($1) AND released_at IS NOT NULL AND reaped_at IS NOT NULL",
    )
    .bind(vec![dead_pid, lapsed])
    .fetch_one(pool)
    .await?;
    assert_eq!(released, 2);
    fx.db.cleanup().await
}
