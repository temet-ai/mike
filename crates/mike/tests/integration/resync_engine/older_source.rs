use mike::resync::worker::{ResyncStatusHandle, run_once};
use sqlx::PgPool;

use super::seed::seed_source;
use super::support::{connect, count};
use crate::test_db::TestDb;

const SESSION_ORIGIN: [i64; 2] = [20261231211300, 20261231211301];

async fn undo_session_origin(source: &PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "ALTER TABLE sessions.sessions
            DROP COLUMN launcher, DROP COLUMN launcher_rule, DROP COLUMN launched_for",
    )
    .execute(source)
    .await?;
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = ANY($1)")
        .bind(SESSION_ORIGIN.as_slice())
        .execute(source)
        .await?;
    Ok(())
}

#[tokio::test]
async fn run_once_source_last_migrated_by_an_older_mike_is_drained() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let source_db = test_db.acquire_isolated().await?;
    let dest_db = test_db.acquire_isolated().await?;
    let source = connect(&source_db.database_url).await?;
    let dest = connect(&dest_db.database_url).await?;
    undo_session_origin(&source).await?;
    seed_source(&source).await?;

    run_once(
        &source,
        &dest,
        &dest_db.database_url,
        &ResyncStatusHandle::default(),
    )
    .await?;

    assert_eq!(count(&dest, "requests.requests").await?, 2);
    source.close().await;
    dest.close().await;
    source_db.cleanup().await?;
    dest_db.cleanup().await?;
    Ok(())
}
