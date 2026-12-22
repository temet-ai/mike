use std::time::Duration;

use sqlx::migrate::{Migrate as _, MigrateError, Migration, MigrationType, Migrator};
use sqlx::{AssertSqlSafe, Connection as _, PgConnection, SqlSafeStr as _};

use super::{Installed, source};
use crate::store::persistence::PersistError;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

const FIRST: i64 = 10;
const SECOND: i64 = 20;
const THIRD: i64 = 30;

fn step(version: i64) -> Migration {
    Migration::new(
        version,
        format!("step {version}").into(),
        MigrationType::Simple,
        AssertSqlSafe(format!("CREATE TABLE step_{version} (id bigint)")).into_sql_str(),
        false,
    )
}

fn binary_with(versions: &[i64]) -> Installed {
    let strict = Migrator {
        migrations: versions.iter().copied().map(step).collect(),
        ..Migrator::DEFAULT
    };
    let serve = source::copy(&strict);
    Installed::new(strict, serve)
}

struct Unmigrated {
    db: TestDbHandle,
    conn: PgConnection,
}

impl Unmigrated {
    async fn new() -> anyhow::Result<Self> {
        let factory = TestDb::bootstrap()
            .await?
            .ok_or_else(|| anyhow::anyhow!("test database is required"))?;
        let db = factory.acquire_isolated().await?;
        let mut conn = PgConnection::connect(&db.database_url).await?;
        sqlx::query("DROP TABLE _sqlx_migrations")
            .execute(&mut conn)
            .await?;
        Ok(Self { db, conn })
    }

    async fn brought_current_by(versions: &[i64]) -> anyhow::Result<Self> {
        let mut unmigrated = Self::new().await?;
        binary_with(versions)
            .bring_current(&mut unmigrated.conn)
            .await?;
        Ok(unmigrated)
    }

    async fn edit_ledger(&mut self, statement: &'static str) -> anyhow::Result<()> {
        let edited = sqlx::query(statement).execute(&mut self.conn).await?;
        anyhow::ensure!(edited.rows_affected() == 1, "{statement}");
        Ok(())
    }

    async fn applied(&mut self) -> anyhow::Result<Vec<i64>> {
        Ok(
            sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
                .fetch_all(&mut self.conn)
                .await?,
        )
    }

    async fn step_tables(&mut self) -> anyhow::Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT relname::text FROM pg_class WHERE relname ~ '^step_[0-9]+$' ORDER BY relname",
        )
        .fetch_all(&mut self.conn)
        .await?)
    }

    async fn finish(self) -> anyhow::Result<()> {
        self.conn.close().await?;
        self.db.cleanup().await
    }
}

#[tokio::test]
async fn bring_current_empty_ledger_applies_every_migration() -> anyhow::Result<()> {
    let mut db = Unmigrated::new().await?;
    binary_with(&[FIRST, SECOND])
        .bring_current(&mut db.conn)
        .await?;
    assert_eq!(db.applied().await?, [FIRST, SECOND]);
    assert_eq!(db.step_tables().await?, ["step_10", "step_20"]);
    db.finish().await
}

#[tokio::test]
async fn bring_current_database_behind_the_binary_applies_what_is_missing() -> anyhow::Result<()> {
    let mut db = Unmigrated::brought_current_by(&[FIRST]).await?;
    binary_with(&[FIRST, SECOND, THIRD])
        .bring_current(&mut db.conn)
        .await?;
    assert_eq!(db.applied().await?, [FIRST, SECOND, THIRD]);
    assert_eq!(db.step_tables().await?, ["step_10", "step_20", "step_30"]);
    db.finish().await
}

#[tokio::test]
async fn bring_current_database_ahead_of_the_binary_serves_and_keeps_its_ledger()
-> anyhow::Result<()> {
    let mut db = Unmigrated::brought_current_by(&[FIRST, SECOND, THIRD]).await?;
    binary_with(&[FIRST, SECOND])
        .bring_current(&mut db.conn)
        .await?;
    assert_eq!(db.applied().await?, [FIRST, SECOND, THIRD]);
    db.finish().await
}

#[tokio::test]
async fn bring_current_database_both_ahead_and_behind_refuses_and_applies_nothing()
-> anyhow::Result<()> {
    let mut db = Unmigrated::brought_current_by(&[FIRST, THIRD]).await?;
    let refused = binary_with(&[FIRST, SECOND])
        .bring_current(&mut db.conn)
        .await;
    assert!(
        matches!(&refused, Err(PersistError::SchemaNotCurrent(reason)) if reason.contains("20")),
        "{refused:?}"
    );
    assert_eq!(db.applied().await?, [FIRST, THIRD]);
    db.finish().await
}

#[tokio::test]
async fn bring_current_half_applied_migration_refuses_with_nothing_pending() -> anyhow::Result<()> {
    let mut db = Unmigrated::brought_current_by(&[FIRST, SECOND]).await?;
    db.edit_ledger("UPDATE _sqlx_migrations SET success = false WHERE version = 20")
        .await?;
    let refused = binary_with(&[FIRST, SECOND])
        .bring_current(&mut db.conn)
        .await;
    assert!(
        matches!(&refused, Err(PersistError::SchemaNotCurrent(reason))
            if reason.contains("failed migration 20")),
        "{refused:?}"
    );
    db.finish().await
}

#[tokio::test]
async fn bring_current_migration_changed_after_it_was_applied_refuses_with_nothing_pending()
-> anyhow::Result<()> {
    let mut db = Unmigrated::brought_current_by(&[FIRST, SECOND]).await?;
    db.edit_ledger("UPDATE _sqlx_migrations SET checksum = '\\x00' WHERE version = 10")
        .await?;
    let refused = binary_with(&[FIRST, SECOND])
        .bring_current(&mut db.conn)
        .await;
    assert!(
        matches!(
            &refused,
            Err(PersistError::Migration(MigrateError::VersionMismatch(
                FIRST
            )))
        ),
        "{refused:?}"
    );
    db.finish().await
}

#[tokio::test]
async fn bring_current_ledger_row_removed_by_hand_runs_that_migration_again() -> anyhow::Result<()>
{
    let mut db = Unmigrated::brought_current_by(&[FIRST, SECOND]).await?;
    db.edit_ledger("DELETE FROM _sqlx_migrations WHERE version = 20")
        .await?;
    let refused = binary_with(&[FIRST, SECOND])
        .bring_current(&mut db.conn)
        .await;
    assert!(
        matches!(
            &refused,
            Err(PersistError::Migration(MigrateError::ExecuteMigration(
                _,
                SECOND
            )))
        ),
        "{refused:?}"
    );
    assert_eq!(db.applied().await?, [FIRST]);
    db.finish().await
}

#[tokio::test]
async fn bring_current_up_to_date_database_does_not_wait_for_the_migration_lock()
-> anyhow::Result<()> {
    let mut db = Unmigrated::brought_current_by(&[FIRST, SECOND]).await?;
    let mut migrating = PgConnection::connect(&db.db.database_url).await?;
    migrating.lock().await?;
    let started = tokio::time::timeout(
        Duration::from_secs(5),
        binary_with(&[FIRST, SECOND]).bring_current(&mut db.conn),
    )
    .await;
    migrating.unlock().await?;
    migrating.close().await?;
    started??;
    db.finish().await
}
