use sqlx::{AssertSqlSafe, Connection as _, Executor, PgConnection};
use uuid::Uuid;

use super::super::handle::{TestDb, TestDbHandle};
use super::super::provisioning::{TEST_DB_PREFIX, close_logins, drop_database, template_db_name};
use super::super::requirements::admin_url;
use super::super::url::extract_db_name;
use super::{describe, lease_spare, recycle_or_drop, restore, spare_prefix};

const ORDINARY_WRITES: &str = "
    INSERT INTO projects.projects (project_path, display_name)
        SELECT 'recycled-' || n, 'recycled' FROM generate_series(1, 20) n;
    INSERT INTO sessions.sessions (session_uuid, project_id)
        SELECT gen_random_uuid(), id FROM projects.projects;
    UPDATE steering.modes SET description = 'changed' WHERE code = 'drive';
    DELETE FROM projects.machines";

async fn private_db() -> anyhow::Result<TestDbHandle> {
    TestDb::bootstrap()
        .await?
        .ok_or_else(|| anyhow::anyhow!("test database is required"))?
        .acquire_isolated()
        .await
}

async fn run_and_close(url: &str, sql: &'static str) -> anyhow::Result<()> {
    let mut conn = PgConnection::connect(url).await?;
    conn.execute(AssertSqlSafe(sql)).await?;
    conn.close().await?;
    Ok(())
}

async fn restored_after(db: &TestDbHandle, sql: &'static str) -> anyhow::Result<bool> {
    let admin_url = admin_url()?;
    let mut admin = PgConnection::connect(&admin_url).await?;
    let db_name = extract_db_name(&db.database_url)?;
    run_and_close(&db.database_url, sql).await?;
    close_logins(&mut admin, &db_name).await?;
    let restored = restore(&mut admin, &admin_url, template_db_name()?, &db_name).await?;
    admin.close().await?;
    Ok(restored)
}

async fn description_of(db: &TestDbHandle) -> anyhow::Result<String> {
    let mut conn = PgConnection::connect(&db.database_url).await?;
    let described = describe(&mut conn).await?;
    conn.close().await?;
    Ok(described)
}

async fn exists(admin: &mut PgConnection, name_part: &str) -> anyhow::Result<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT FROM pg_database WHERE strpos(datname, $1) > 0)")
            .bind(name_part)
            .fetch_one(admin)
            .await?,
    )
}

#[tokio::test]
async fn restore_after_ordinary_writes_leaves_what_a_new_clone_holds() -> anyhow::Result<()> {
    let db = private_db().await?;
    let before = description_of(&db).await?;
    for _ in 0..2 {
        assert!(restored_after(&db, ORDINARY_WRITES).await?);
        assert_eq!(description_of(&db).await?, before);
    }
    db.cleanup().await
}

#[tokio::test]
async fn restore_after_a_change_it_cannot_undo_refuses() -> anyhow::Result<()> {
    for change in [
        "CREATE SCHEMA left_behind",
        "ALTER TABLE projects.projects ALTER COLUMN display_name SET DEFAULT 'changed'",
        "ALTER TABLE projects.projects DISABLE TRIGGER ALL",
        "ANALYZE steering.modes",
        "VACUUM projects.projects",
        "DO $$ BEGIN EXECUTE format('ALTER DATABASE %I SET work_mem = 1024',
            current_database()); END $$",
        "INSERT INTO projects.projects (project_path, display_name)
            SELECT 'recycled-' || n, repeat('x', 200) FROM generate_series(1, 400) n",
    ] {
        let db = private_db().await?;
        assert!(!restored_after(&db, change).await?, "{change}");
        db.cleanup().await?;
    }
    Ok(())
}

#[tokio::test]
async fn lease_spare_hands_each_spare_out_once() -> anyhow::Result<()> {
    let mut admin = PgConnection::connect(&admin_url()?).await?;
    let template = format!(
        "{TEST_DB_PREFIX}template_{}",
        &Uuid::new_v4().simple().to_string()[..16]
    );
    let spare = format!("{}0", spare_prefix(&template));
    let leased = format!("{TEST_DB_PREFIX}{}", Uuid::new_v4().simple());
    admin
        .execute(AssertSqlSafe(format!("CREATE DATABASE \"{spare}\"")))
        .await?;

    let first = lease_spare(&mut admin, &template, &leased).await?;
    let second = lease_spare(&mut admin, &template, &format!("{leased}b")).await?;
    let renamed = exists(&mut admin, &leased).await? && !exists(&mut admin, &spare).await?;
    drop_database(&mut admin, &leased).await?;
    drop_database(&mut admin, &spare).await?;
    admin.close().await?;

    assert!(first, "the spare is leased under the asked name");
    assert!(!second, "a leased spare is not handed out again");
    assert!(renamed);
    Ok(())
}

#[tokio::test]
async fn recycle_without_a_described_template_drops_the_database() -> anyhow::Result<()> {
    let admin_url = admin_url()?;
    let mut admin = PgConnection::connect(&admin_url).await?;
    let own_name = Uuid::new_v4().simple().to_string();
    let db_name = format!("{TEST_DB_PREFIX}{own_name}");
    admin
        .execute(AssertSqlSafe(format!("CREATE DATABASE \"{db_name}\"")))
        .await?;

    let template = format!("{TEST_DB_PREFIX}template_unknown");
    recycle_or_drop(&mut admin, &admin_url, &template, &db_name).await?;
    let left = exists(&mut admin, &own_name[..16]).await?;
    admin.close().await?;

    assert!(!left, "no database keeps the name, not even as a spare");
    Ok(())
}
