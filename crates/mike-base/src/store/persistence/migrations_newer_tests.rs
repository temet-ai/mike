use super::run_patient;
use crate::store::persistence::test_support::TestDb;

#[tokio::test]
async fn run_patient_with_a_migration_from_a_newer_binary_still_starts() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    run_patient(&db.database_url).await?;
    let pool = sqlx::PgPool::connect(&db.database_url).await?;
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         VALUES (99991231235959, 'from a newer mike', true, '\\x00'::bytea, 0)",
    )
    .execute(&pool)
    .await?;
    pool.close().await;
    run_patient(&db.database_url).await?;
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn run_patient_refuses_a_pending_migration_that_sorts_below_an_applied_one()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    run_patient(&db.database_url).await?;
    let pool = sqlx::PgPool::connect(&db.database_url).await?;
    let lowered: i64 = sqlx::query_scalar(
        "DELETE FROM _sqlx_migrations
          WHERE version = (SELECT max(version) FROM _sqlx_migrations
                            WHERE version < (SELECT max(version) FROM _sqlx_migrations))
          RETURNING version",
    )
    .fetch_one(&pool)
    .await?;

    let refused = run_patient(&db.database_url).await;

    let applied_again: i64 =
        sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE version = $1")
            .bind(lowered)
            .fetch_one(&pool)
            .await?;
    pool.close().await;
    db.cleanup().await?;
    assert!(
        refused.is_err(),
        "serve must refuse a pending migration below an applied one, as migrate-check does"
    );
    assert_eq!(
        applied_again, 0,
        "the out-of-order migration was not applied"
    );
    Ok(())
}
