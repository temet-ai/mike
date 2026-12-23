use std::time::Duration;

use sqlx::Connection as _;
use sqlx::migrate::Migrate as _;

use super::TestDb;
use crate::store::persistence::{PersistHandle, migrations};

#[tokio::test]
async fn prepared_fixture_connects_while_migration_lock_is_held() -> anyhow::Result<()> {
    let factory = TestDb::bootstrap()
        .await?
        .ok_or_else(|| anyhow::anyhow!("test database is required"))?;
    let db = factory.acquire_isolated().await?;
    let mut migration = sqlx::PgConnection::connect(&db.database_url).await?;
    migration.lock().await?;
    let connected = tokio::time::timeout(Duration::from_secs(2), db.persist()).await;
    migration.unlock().await?;
    migration.close().await?;
    let handle = connected??;
    handle.ping().await?;
    handle.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn historical_fixture_retains_migration_validation() -> anyhow::Result<()> {
    let factory = TestDb::bootstrap()
        .await?
        .ok_or_else(|| anyhow::anyhow!("test database is required"))?;
    let version = migrations::installed_migrator()
        .await?
        .iter()
        .rev()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("two migrations are required"))?
        .version;
    let db = factory.acquire_at_version(version).await?;
    let handle = db.persist().await?;
    migrations::require_current(handle.pool()).await?;
    handle.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn connect_on_a_test_database_gives_it_the_test_limits() -> anyhow::Result<()> {
    let factory = TestDb::bootstrap()
        .await?
        .ok_or_else(|| anyhow::anyhow!("test database is required"))?;
    let db = factory.acquire_isolated().await?;
    let handle = PersistHandle::connect(&db.database_url).await?;
    let limits: (String, String) = sqlx::query_as(
        "SELECT current_setting('lock_timeout'), current_setting('statement_timeout')",
    )
    .fetch_one(handle.pool())
    .await?;
    assert_eq!(limits, ("1min".to_owned(), "2min".to_owned()));
    handle.pool().close().await;
    db.cleanup().await
}
