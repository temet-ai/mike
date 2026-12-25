use std::sync::OnceLock;
use std::time::Duration;

use sqlx::migrate::Migrator;
use sqlx::{AssertSqlSafe, Connection as _, Executor, PgConnection, Row as _};
use uuid::Uuid;

use super::sessions::{ensure_host_machine, ensure_test_machine};
use super::url::{extract_db_name, extract_host_port, replace_db_name};
use crate::store::persistence::migrations::{installed_migrator, source};

static TEMPLATE_DB_NAME: OnceLock<String> = OnceLock::new();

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

#[derive(Debug, Clone, Copy)]
struct RunNames<'a> {
    shared: &'a str,
    of_run: &'a str,
}

const RUN_NAMES: RunNames<'static> = RunNames {
    shared: "claude_proxy_test_suite_",
    of_run: "claude_proxy_test_of_run_",
};

impl RunNames<'_> {
    fn cover(self, database: &str) -> bool {
        database.starts_with(self.shared) || database.starts_with(self.of_run)
    }
}

const RUN_ALIVE_KEY: i32 = 0x7275_6e73;

const TEMPLATE_SWEEP_MIN_AGE_MINUTES: i32 = 2 * 60;

const LOGIN_CLOSE_POLL: Duration = Duration::from_millis(2);

const LOGIN_CLOSE_POLLS: usize = 250;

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

pub async fn guard_against_capture_instance(admin: &mut PgConnection) -> anyhow::Result<()> {
    refuse_instance_hosting(admin, DEV_DB_NAME).await
}

async fn refuse_instance_hosting(admin: &mut PgConnection, marker_db: &str) -> anyhow::Result<()> {
    if database_exists(admin, marker_db).await? {
        anyhow::bail!(
            "the instance behind MIKE_TEST_ADMIN_URL hosts the '{marker_db}' capture database \
             (mike#314). Tests never provision databases on it; use the throwaway instance from \
             scripts/test-db/up.sh."
        );
    }
    Ok(())
}

async fn database_exists(admin: &mut PgConnection, name: &str) -> anyhow::Result<bool> {
    let find = format!("SELECT FROM pg_database WHERE datname = '{name}'");
    let found = sqlx::raw_sql(AssertSqlSafe(find))
        .fetch_optional(admin)
        .await?;
    Ok(found.is_some())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Template {
    seeded_host: Option<Uuid>,
}

impl Template {
    pub fn holds_machines_of(self, host: Uuid) -> bool {
        self.seeded_host == Some(host)
    }
}

pub async fn prepare_template_db(
    admin: &mut PgConnection,
    admin_url: &str,
    host: Uuid,
) -> anyhow::Result<Template> {
    let template_name = template_db_name()?;
    if let Some(ready) = ready_template(admin, template_name).await? {
        return Ok(ready);
    }

    sqlx::query!("SELECT pg_advisory_lock($1)", TEMPLATE_DB_ADVISORY_KEY)
        .fetch_one(&mut *admin)
        .await?;
    let result = build_template(admin, admin_url, template_name, host).await;
    let _ = sqlx::query!("SELECT pg_advisory_unlock($1)", TEMPLATE_DB_ADVISORY_KEY)
        .fetch_one(admin)
        .await;
    result
}

async fn build_template(
    admin: &mut PgConnection,
    admin_url: &str,
    template_name: &str,
    host: Uuid,
) -> anyhow::Result<Template> {
    if let Some(ready) = ready_template(admin, template_name).await? {
        return Ok(ready);
    }
    if !database_exists(admin, template_name).await? {
        let stmt = format!("CREATE DATABASE \"{template_name}\"");
        ignore_duplicate_database(admin.execute(AssertSqlSafe(stmt)).await.map(|_| ()))?;
    }

    let mut template = PgConnection::connect(&replace_db_name(admin_url, template_name)?).await?;
    installed_migrator().await?.run(&mut template).await?;
    ensure_host_machine(&mut template, host).await?;
    ensure_test_machine(&mut template).await?;
    template.close().await?;
    mark_template_ready(admin, template_name, host).await?;
    Ok(Template {
        seeded_host: Some(host),
    })
}

async fn ready_template(
    admin: &mut PgConnection,
    template_name: &str,
) -> anyhow::Result<Option<Template>> {
    let find = format!(
        "SELECT shobj_description(oid, 'pg_database')
           FROM pg_database WHERE datname = '{template_name}' AND datistemplate"
    );
    let ready = sqlx::raw_sql(AssertSqlSafe(find))
        .fetch_optional(admin)
        .await?;
    let Some(ready) = ready else {
        return Ok(None);
    };
    let seeded: Option<String> = ready.try_get(0)?;
    Ok(Some(Template {
        seeded_host: seeded.and_then(|host| host.parse().ok()),
    }))
}

async fn mark_template_ready(
    admin: &mut PgConnection,
    template_name: &str,
    host: Uuid,
) -> anyhow::Result<()> {
    admin
        .execute(AssertSqlSafe(format!(
            "COMMENT ON DATABASE \"{template_name}\" IS '{host}'"
        )))
        .await?;
    admin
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

pub async fn create_database_from_template(
    admin: &mut PgConnection,
    admin_url: &str,
    host: Uuid,
    db_name: &str,
) -> anyhow::Result<()> {
    let template_name = template_db_name()?;
    let stmt =
        format!("CREATE DATABASE \"{db_name}\" TEMPLATE \"{template_name}\" STRATEGY FILE_COPY");
    let mut res = admin.execute(AssertSqlSafe(stmt.clone())).await.map(|_| ());
    if is_missing_template(&res) {
        prepare_template_db(admin, admin_url, host).await?;
        res = admin.execute(AssertSqlSafe(stmt)).await.map(|_| ());
    }
    ignore_duplicate_database(res)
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
    format!("{}{sanitised}", RUN_NAMES.shared)
}

pub async fn mark_run_alive(admin: &mut PgConnection, run_db: &str) -> anyhow::Result<RunKey> {
    let mark = format!(
        "SELECT hashtext('{run_db}'),
                pg_advisory_lock_shared({RUN_ALIVE_KEY}, hashtext('{run_db}'))"
    );
    let marked = sqlx::raw_sql(AssertSqlSafe(mark)).fetch_one(admin).await?;
    Ok(RunKey(marked.try_get(0)?))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunKey(i32);

impl RunKey {
    pub fn database_name(self) -> String {
        let unique = Uuid::new_v4().as_u64_pair().0;
        format!("{}{:08x}_{unique:016x}", RUN_NAMES.of_run, self.0)
    }
}

pub async fn ensure_run_db(
    admin: &mut PgConnection,
    admin_url: &str,
    host: Uuid,
    run_db: &str,
) -> anyhow::Result<()> {
    if database_exists(admin, run_db).await? {
        return Ok(());
    }
    sqlx::query!("SELECT pg_advisory_lock($1)", RUN_DB_ADVISORY_KEY)
        .fetch_one(&mut *admin)
        .await?;
    let result = create_run_db(admin, admin_url, host, run_db).await;
    let _ = sqlx::query!("SELECT pg_advisory_unlock($1)", RUN_DB_ADVISORY_KEY)
        .fetch_one(admin)
        .await;
    result
}

async fn create_run_db(
    admin: &mut PgConnection,
    admin_url: &str,
    host: Uuid,
    run_db: &str,
) -> anyhow::Result<()> {
    if database_exists(admin, run_db).await? {
        return Ok(());
    }
    sweep_finished_runs(admin, RUN_NAMES, run_db).await?;
    sweep_orphan_test_dbs(admin, run_db).await?;
    sweep_stale_templates(
        admin,
        TEMPLATE_NAME_PREFIX,
        template_db_name()?,
        TEMPLATE_SWEEP_MIN_AGE_MINUTES,
    )
    .await?;
    create_database_from_template(admin, admin_url, host, run_db).await
}

async fn sweep_finished_runs(
    admin: &mut PgConnection,
    names: RunNames<'_>,
    keep_run_db: &str,
) -> anyhow::Result<()> {
    let databases: Vec<(String, i32)> = sqlx::query_as(
        "SELECT datname, run
           FROM (SELECT datname::text,
                        CASE WHEN starts_with(datname, $1) THEN hashtext(datname::text)
                             WHEN datname ~ ('^' || $2 || '[0-9a-f]{8}_')
                             THEN ('x' || substr(datname, length($2) + 1, 8))::bit(32)::int4
                        END AS run
                   FROM pg_database) named
          WHERE run <> hashtext($3)",
    )
    .bind(names.shared)
    .bind(names.of_run)
    .bind(keep_run_db)
    .fetch_all(&mut *admin)
    .await?;
    for (database, run) in databases {
        let finished: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1, $2)")
            .bind(RUN_ALIVE_KEY)
            .bind(run)
            .fetch_one(&mut *admin)
            .await?;
        if finished {
            let _ = admin
                .execute(AssertSqlSafe(format!(
                    "DROP DATABASE IF EXISTS \"{database}\" WITH (FORCE)"
                )))
                .await;
            sqlx::query("SELECT pg_advisory_unlock($1, $2)")
                .bind(RUN_ALIVE_KEY)
                .bind(run)
                .execute(&mut *admin)
                .await?;
        }
    }
    Ok(())
}

async fn sweep_orphan_test_dbs(admin: &mut PgConnection, keep_run_db: &str) -> anyhow::Result<()> {
    sweep_orphans(admin, SWEEP_NAME_PREFIX, keep_run_db, SWEEP_MIN_AGE_MINUTES).await
}

async fn sweep_orphans(
    admin: &mut PgConnection,
    name_prefix: &str,
    keep_run_db: &str,
    min_age_minutes: i32,
) -> anyhow::Result<()> {
    let mut orphans = sqlx::query_scalar!(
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
    .fetch_all(&mut *admin)
    .await?;
    orphans.retain(|name| !RUN_NAMES.cover(name));
    drop_databases(admin, orphans).await;
    Ok(())
}

async fn sweep_stale_templates(
    admin: &mut PgConnection,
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
    .fetch_all(&mut *admin)
    .await?;
    for name in &stale {
        let _ = admin
            .execute(AssertSqlSafe(format!(
                "ALTER DATABASE \"{name}\" IS_TEMPLATE false"
            )))
            .await;
    }
    drop_databases(admin, stale).await;
    Ok(())
}

async fn drop_databases(admin: &mut PgConnection, names: Vec<String>) {
    for name in names {
        let _ = admin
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
    let mut historical = source::copy(installed_migrator().await?);
    historical
        .migrations
        .to_mut()
        .retain(|migration| migration.version <= version);
    Ok(historical)
}

pub async fn create_database_at_version(
    admin: &mut PgConnection,
    admin_url: &str,
    db_name: &str,
    version: i64,
) -> anyhow::Result<()> {
    admin
        .execute(AssertSqlSafe(format!("CREATE DATABASE \"{db_name}\"")))
        .await?;
    let migrator = migrator_up_to(version).await?;
    let mut created = PgConnection::connect(&replace_db_name(admin_url, db_name)?).await?;
    let ran = migrator.run(&mut created).await;
    created.close().await?;
    ran?;
    Ok(())
}

pub async fn drop_database(admin: &mut PgConnection, db_name: &str) -> anyhow::Result<()> {
    close_logins(admin, db_name).await?;
    let drop_stmt = format!("DROP DATABASE IF EXISTS \"{db_name}\" WITH (FORCE)");
    admin.execute(AssertSqlSafe(drop_stmt)).await?;
    Ok(())
}

async fn close_logins(admin: &mut PgConnection, db_name: &str) -> anyhow::Result<()> {
    let close = format!(
        "SELECT count(pg_terminate_backend(pid)) FROM pg_stat_get_activity(NULL)
          WHERE datid = (SELECT oid FROM pg_database WHERE datname = '{db_name}')"
    );
    for _ in 0..LOGIN_CLOSE_POLLS {
        let open: i64 = sqlx::raw_sql(AssertSqlSafe(close.clone()))
            .fetch_one(&mut *admin)
            .await?
            .try_get(0)?;
        if open == 0 {
            break;
        }
        tokio::time::sleep(LOGIN_CLOSE_POLL).await;
    }
    Ok(())
}

#[cfg(test)]
#[path = "provisioning_tests.rs"]
mod tests;
