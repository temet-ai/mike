use sqlx::{AssertSqlSafe, Connection as _, Executor, PgConnection};
use uuid::Uuid;

use super::super::handle::{TestDb, TestDbHandle};
use super::super::provisioning::{TEST_DB_PREFIX, close_logins, drop_database, template_db_name};
use super::super::requirements::admin_url;
use super::super::url::{extract_db_name, replace_db_name};
use super::{describe, lease_restored, lease_spare, leave_spare, restore, spare_prefix};

const ORDINARY_WRITES: &str = "
    INSERT INTO projects.projects (project_path, display_name)
        SELECT 'recycled-' || n, 'recycled' FROM generate_series(1, 20) n;
    INSERT INTO sessions.sessions (session_uuid, project_id)
        SELECT gen_random_uuid(), id FROM projects.projects;
    UPDATE steering.modes SET description = 'changed' WHERE code = 'drive';
    DELETE FROM projects.machines";

const REWRITE_THE_CHANGE_LOG: &str = "
    UPDATE config.change_log SET detail = detail || '{\"seen\": true}' WHERE id % 3 = 0;
    INSERT INTO config.change_log (subject_kind, subject_key, op, via)
        SELECT 'toggle', 'recycled-' || n, 'update', 'sql' FROM generate_series(1, 20) n";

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
    let mut admin = PgConnection::connect(&admin_url()?).await?;
    let db_name = extract_db_name(&db.database_url)?;
    run_and_close(&db.database_url, sql).await?;
    close_logins(&mut admin, &db_name).await?;
    let mut conn = PgConnection::connect(&db.database_url).await?;
    let restored = restore(&mut admin, &mut conn, template_db_name()?).await?;
    conn.close().await?;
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
async fn restore_of_a_table_of_several_pages_keeps_the_row_order() -> anyhow::Result<()> {
    let db = private_db().await?;
    let before = description_of(&db).await?;
    for _ in 0..4 {
        assert!(restored_after(&db, REWRITE_THE_CHANGE_LOG).await?);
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
async fn lease_of_a_spare_whose_template_is_not_described_drops_it() -> anyhow::Result<()> {
    let admin_url = admin_url()?;
    let mut admin = PgConnection::connect(&admin_url).await?;
    let own_name = Uuid::new_v4().simple().to_string();
    let db_name = format!("{TEST_DB_PREFIX}{own_name}");
    let template = format!("{TEST_DB_PREFIX}template_{}", &own_name[16..]);
    admin
        .execute(AssertSqlSafe(format!("CREATE DATABASE \"{db_name}\"")))
        .await?;
    let url = replace_db_name(&admin_url, &db_name)?;
    for sql in [
        "CREATE TABLE written (id int)",
        "SELECT pg_stat_force_next_flush()",
        "SELECT pg_stat_reset()",
        "INSERT INTO written VALUES (1)",
    ] {
        run_and_close(&url, sql).await?;
    }

    leave_spare(&mut admin, &template, &db_name).await?;
    let left = exists(&mut admin, &own_name[..16]).await?;
    let leased = lease_restored(&mut admin, &admin_url, &template, &db_name).await?;
    let still_there = exists(&mut admin, &own_name[..16]).await?;
    admin.close().await?;

    assert!(left, "the used database is a spare");
    assert!(leased.is_none() && !still_there);
    Ok(())
}

#[tokio::test]
async fn persist_after_a_lease_shows_nothing_of_the_test_before() -> anyhow::Result<()> {
    let first = private_db().await?;
    let before = description_of(&first).await?;
    run_and_close(&first.database_url, ORDINARY_WRITES).await?;
    first.cleanup().await?;

    let second = private_db().await?;
    let persist = second.persist().await?;
    let recycled: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM projects.projects WHERE display_name = 'recycled'",
    )
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(recycled, 0);
    assert_eq!(description_of(&second).await?, before);
    second.cleanup().await
}
