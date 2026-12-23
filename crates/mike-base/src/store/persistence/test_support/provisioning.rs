use std::borrow::Cow;
use std::sync::OnceLock;
use std::time::Duration;

use sqlx::AssertSqlSafe;
use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;
use sqlx::{Executor, PgPool};
use tokio::sync::OnceCell;

use super::url::{extract_db_name, extract_host_port, replace_db_name};
use crate::store::persistence::migrations::{installed_migrator, source, with_migrations};

static TEMPLATE_DB_NAME: OnceLock<String> = OnceLock::new();

static INSTANCE_PREPARED: OnceCell<()> = OnceCell::const_new();

fn template_db_name() -> anyhow::Result<&'static str> {
    if let Some(name) = TEMPLATE_DB_NAME.get() {
        return Ok(name);
    }
    let fingerprint = source::fingerprint(&source::folder()?)?;
    Ok(TEMPLATE_DB_NAME.get_or_init(|| format!("{TEMPLATE_NAME_PREFIX}{fingerprint}")))
}

const DEV_DB_NAME: &str = "claude_proxy";

const RUN_DB_ADVISORY_KEY: i64 = 0x7072_7879_7464_6273;

const TEMPLATE_DB_ADVISORY_KEY: i64 = 0x7072_7879_7464_746d;

const CAPTURE_INSTANCE_PORT: &str = "5440";

const SWEEP_MIN_AGE_MINUTES: i32 = 60;

const SWEEP_NAME_PREFIX: &str = "claude_proxy_test_";

const TEMPLATE_NAME_PREFIX: &str = "claude_proxy_test_template_";

const TEMPLATE_SWEEP_MIN_AGE_MINUTES: i32 = 2 * 60;

const CONNECTIONS_END_POLL: Duration = Duration::from_millis(2);

const CONNECTIONS_END_WITHIN: Duration = Duration::from_secs(1);

pub fn guard_against_dev_db(admin_url: &str) -> anyhow::Result<()> {
    let db = extract_db_name(admin_url)?;
    if db == DEV_DB_NAME {
        anyhow::bail!(
            "MIKE_TEST_ADMIN_URL points at '{DEV_DB_NAME}' — the dev database. \
             Point it at 'postgres' (the admin DB) instead; tests will provision per-test clones."
        );
    }
    let host_port = extract_host_port(admin_url)?;
    if host_port.rsplit(':').next() == Some(CAPTURE_INSTANCE_PORT) {
        anyhow::bail!(
            "MIKE_TEST_ADMIN_URL points at {host_port}, the live capture instance (mike#314). \
             Tests never run against it; start the throwaway instance with scripts/test-db/up.sh \
             and point MIKE_TEST_ADMIN_URL at 127.0.0.1 port 6667."
        );
    }
    Ok(())
}

async fn prepare_instance(admin_pool: &PgPool, admin_url: &str) -> anyhow::Result<()> {
    refuse_instance_hosting(admin_pool, DEV_DB_NAME).await?;
    prepare_template_db(admin_pool, admin_url).await
}

async fn connect_prepared(admin_url: &str) -> anyhow::Result<PgPool> {
    let admin_pool = connect_single(admin_url).await?;
    INSTANCE_PREPARED
        .get_or_try_init(|| prepare_instance(&admin_pool, admin_url))
        .await?;
    Ok(admin_pool)
}

async fn refuse_instance_hosting(admin_pool: &PgPool, marker_db: &str) -> anyhow::Result<()> {
    let hosts_marker = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1) AS "exists!""#,
        marker_db,
    )
    .fetch_one(admin_pool)
    .await?;
    if hosts_marker {
        anyhow::bail!(
            "the instance behind MIKE_TEST_ADMIN_URL hosts the '{marker_db}' capture database \
             (mike#314). Tests never provision databases on it; use the throwaway instance from \
             scripts/test-db/up.sh."
        );
    }
    Ok(())
}

async fn prepare_template_db(admin_pool: &PgPool, admin_url: &str) -> anyhow::Result<()> {
    let template_name = template_db_name()?;
    if template_is_ready(admin_pool, template_name).await? {
        return Ok(());
    }

    sqlx::query!("SELECT pg_advisory_lock($1)", TEMPLATE_DB_ADVISORY_KEY)
        .fetch_one(admin_pool)
        .await?;

    let result = async {
        if template_is_ready(admin_pool, template_name).await? {
            return anyhow::Ok(());
        }
        if !database_exists(admin_pool, template_name).await? {
            let stmt = format!("CREATE DATABASE \"{template_name}\"");
            ignore_duplicate_database(admin_pool.execute(AssertSqlSafe(stmt)).await.map(|_| ()))?;
        }

        let template_url = replace_db_name(admin_url, template_name)?;
        let template_pool = connect_single(&template_url).await?;
        installed_migrator().await?.run(&template_pool).await?;
        template_pool.close().await;
        mark_template_ready(admin_pool, template_name).await
    }
    .await;

    let _ = sqlx::query!("SELECT pg_advisory_unlock($1)", TEMPLATE_DB_ADVISORY_KEY)
        .fetch_one(admin_pool)
        .await;
    result
}

async fn template_is_ready(admin_pool: &PgPool, template_name: &str) -> anyhow::Result<bool> {
    let ready: Option<bool> =
        sqlx::query_scalar("SELECT datistemplate FROM pg_database WHERE datname = $1")
            .bind(template_name)
            .fetch_optional(admin_pool)
            .await?;
    Ok(ready == Some(true))
}

async fn mark_template_ready(admin_pool: &PgPool, template_name: &str) -> anyhow::Result<()> {
    admin_pool
        .execute(AssertSqlSafe(format!(
            "ALTER DATABASE \"{template_name}\" IS_TEMPLATE true"
        )))
        .await?;
    Ok(())
}

fn is_missing_template<T>(res: &Result<T, sqlx::Error>) -> bool {
    match res {
        Err(sqlx::Error::Database(e)) => {
            let m = e.message();
            m.contains("template database") && m.contains("does not exist")
        }
        _ => false,
    }
}

async fn clone_template(admin_pool: &PgPool, admin_url: &str, db_name: &str) -> anyhow::Result<()> {
    let template_name = template_db_name()?;
    let stmt =
        format!("CREATE DATABASE \"{db_name}\" TEMPLATE \"{template_name}\" STRATEGY FILE_COPY");
    admin_pool.execute("SET file_copy_method = clone").await?;
    let mut res = admin_pool
        .execute(AssertSqlSafe(stmt.clone()))
        .await
        .map(|_| ());
    if is_missing_template(&res) {
        prepare_template_db(admin_pool, admin_url).await?;
        res = admin_pool.execute(AssertSqlSafe(stmt)).await.map(|_| ());
    }
    ignore_duplicate_database(res)
}

pub async fn create_database_from_template(admin_url: &str, db_name: &str) -> anyhow::Result<()> {
    let admin_pool = connect_prepared(admin_url).await?;
    let cloned = clone_template(&admin_pool, admin_url, db_name).await;
    admin_pool.close().await;
    cloned
}

pub fn run_db_name() -> String {
    let run_id = std::env::var("NEXTEST_RUN_ID")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("proc{}", std::process::id()));
    let sanitised: String = run_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("claude_proxy_test_run_{sanitised}")
}

pub async fn ensure_run_db(admin_url: &str, run_db: &str) -> anyhow::Result<()> {
    let admin_pool = connect_prepared(admin_url).await?;
    let ensured = async {
        if database_exists(&admin_pool, run_db).await? {
            return anyhow::Ok(());
        }
        create_run_db(&admin_pool, admin_url, run_db).await
    }
    .await;
    admin_pool.close().await;
    ensured
}

async fn database_exists(admin_pool: &PgPool, name: &str) -> anyhow::Result<bool> {
    let found = sqlx::query_scalar!(
        "SELECT datname::text FROM pg_database WHERE datname = $1",
        name,
    )
    .fetch_optional(admin_pool)
    .await?;
    Ok(found.is_some())
}

async fn create_run_db(admin_pool: &PgPool, admin_url: &str, run_db: &str) -> anyhow::Result<()> {
    sqlx::query!("SELECT pg_advisory_lock($1)", RUN_DB_ADVISORY_KEY)
        .fetch_one(admin_pool)
        .await?;

    let result = async {
        if database_exists(admin_pool, run_db).await? {
            return anyhow::Ok(());
        }
        sweep_orphan_test_dbs(admin_pool, run_db).await?;
        sweep_stale_templates(
            admin_pool,
            TEMPLATE_NAME_PREFIX,
            template_db_name()?,
            TEMPLATE_SWEEP_MIN_AGE_MINUTES,
        )
        .await?;
        clone_template(admin_pool, admin_url, run_db).await
    }
    .await;

    let _ = sqlx::query!("SELECT pg_advisory_unlock($1)", RUN_DB_ADVISORY_KEY)
        .fetch_one(admin_pool)
        .await;
    result
}

async fn sweep_orphan_test_dbs(admin_pool: &PgPool, keep_run_db: &str) -> anyhow::Result<()> {
    sweep_orphans(
        admin_pool,
        SWEEP_NAME_PREFIX,
        keep_run_db,
        SWEEP_MIN_AGE_MINUTES,
    )
    .await
}

async fn sweep_orphans(
    admin_pool: &PgPool,
    name_prefix: &str,
    keep_run_db: &str,
    min_age_minutes: i32,
) -> anyhow::Result<()> {
    let orphans = sqlx::query_scalar!(
        r#"SELECT d.datname::text AS "datname!" FROM pg_database d
          WHERE starts_with(d.datname, $1)
            AND d.datname NOT LIKE 'claude_proxy_test_template%'
            AND d.datname <> $2
            AND NOT EXISTS (SELECT 1 FROM pg_stat_activity a WHERE a.datname = d.datname)
            AND (pg_stat_file('base/' || d.oid || '/PG_VERSION', true)).modification
                < now() - make_interval(mins => $3)"#,
        name_prefix,
        keep_run_db,
        min_age_minutes,
    )
    .fetch_all(admin_pool)
    .await?;
    drop_databases(admin_pool, orphans).await;
    Ok(())
}

async fn sweep_stale_templates(
    admin_pool: &PgPool,
    name_prefix: &str,
    keep_template: &str,
    min_age_minutes: i32,
) -> anyhow::Result<()> {
    let stale: Vec<String> = sqlx::query_scalar(
        "SELECT d.datname::text FROM pg_database d
          WHERE starts_with(d.datname, $1)
            AND d.datname <> $2
            AND NOT EXISTS (SELECT 1 FROM pg_stat_activity a WHERE a.datname = d.datname)
            AND (pg_stat_file('base/' || d.oid || '/PG_VERSION', true)).modification
                < now() - make_interval(mins => $3)",
    )
    .bind(name_prefix)
    .bind(keep_template)
    .bind(min_age_minutes)
    .fetch_all(admin_pool)
    .await?;
    for name in &stale {
        let _ = admin_pool
            .execute(AssertSqlSafe(format!(
                "ALTER DATABASE \"{name}\" IS_TEMPLATE false"
            )))
            .await;
    }
    drop_databases(admin_pool, stale).await;
    Ok(())
}

async fn drop_databases(admin_pool: &PgPool, names: Vec<String>) {
    for name in names {
        let _ = admin_pool
            .execute(AssertSqlSafe(format!("DROP DATABASE IF EXISTS \"{name}\"")))
            .await;
    }
}

fn ignore_duplicate_database(res: Result<(), sqlx::Error>) -> anyhow::Result<()> {
    match res {
        Ok(()) => Ok(()),
        Err(sqlx::Error::Database(db))
            if matches!(db.code().as_deref(), Some("42P04") | Some("23505")) =>
        {
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

pub async fn migrator_up_to(version: i64) -> anyhow::Result<Migrator> {
    let installed = installed_migrator().await?;
    let migrations: Vec<_> = installed
        .migrations
        .iter()
        .filter(|m| m.version <= version)
        .cloned()
        .collect();
    Ok(with_migrations(installed, Cow::Owned(migrations)))
}

pub async fn create_database_at_version(
    admin_url: &str,
    db_name: &str,
    version: i64,
) -> anyhow::Result<()> {
    let admin_pool = connect_prepared(admin_url).await?;
    let created = admin_pool
        .execute(AssertSqlSafe(format!("CREATE DATABASE \"{db_name}\"")))
        .await;
    admin_pool.close().await;
    created?;
    let migrator = migrator_up_to(version).await?;
    let pool = connect_single(&replace_db_name(admin_url, db_name)?).await?;
    let ran = migrator.run(&pool).await;
    pool.close().await;
    ran?;
    Ok(())
}

pub async fn drop_database(admin_url: &str, db_name: &str) -> anyhow::Result<()> {
    let admin_pool = connect_single(admin_url).await?;
    let dropped = async {
        end_connections(&admin_pool, db_name).await?;
        let drop_stmt = format!("DROP DATABASE IF EXISTS \"{db_name}\" WITH (FORCE)");
        admin_pool.execute(AssertSqlSafe(drop_stmt)).await
    }
    .await;
    admin_pool.close().await;
    dropped?;
    Ok(())
}

async fn end_connections(admin_pool: &PgPool, db_name: &str) -> Result<(), sqlx::Error> {
    let started = tokio::time::Instant::now();
    while terminate_connections(admin_pool, db_name).await? > 0
        && started.elapsed() < CONNECTIONS_END_WITHIN
    {
        tokio::time::sleep(CONNECTIONS_END_POLL).await;
    }
    Ok(())
}

async fn terminate_connections(admin_pool: &PgPool, db_name: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT count(pg_terminate_backend(pid)) FROM pg_stat_activity
          WHERE datname = $1 AND pid <> pg_backend_pid()",
    )
    .bind(db_name)
    .fetch_one(admin_pool)
    .await
}

async fn connect_single(url: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new().max_connections(1).connect(url).await?;
    Ok(pool)
}

#[cfg(test)]
#[path = "provisioning_tests.rs"]
mod tests;
