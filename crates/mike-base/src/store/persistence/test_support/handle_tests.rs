use std::time::Duration;

use sqlx::Connection as _;
use sqlx::migrate::Migrate as _;

use super::TestDb;
use crate::store::persistence::migrations;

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
