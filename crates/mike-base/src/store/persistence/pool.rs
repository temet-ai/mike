use std::env;
use std::time::Duration;

use sqlx::ConnectOptions;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgConnection, PgPoolOptions};

use super::error::PersistError;

pub const DEFAULT_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);
pub const SERVER_MAJOR: i32 = 19;

pub async fn require_server_version<'e, E: sqlx::PgExecutor<'e>>(
    executor: E,
) -> Result<(), PersistError> {
    let major = sqlx::query_scalar!(
        r#"SELECT current_setting('server_version_num')::int / 10000 AS "major!""#
    )
    .fetch_one(executor)
    .await?;
    if major != SERVER_MAJOR {
        return Err(PersistError::UnsupportedServerVersion(major));
    }
    Ok(())
}

const MIGRATION_LOCK_TIMEOUT_ENV: &str = "MIKE_MIGRATION_LOCK_TIMEOUT_SECS";
const DEFAULT_MIGRATION_LOCK_TIMEOUT_SECS: u64 = 180;

pub fn migration_lock_timeout_secs() -> u64 {
    lock_timeout_secs_from(env::var(MIGRATION_LOCK_TIMEOUT_ENV).ok().as_deref())
}

fn lock_timeout_secs_from(raw: Option<&str>) -> u64 {
    raw.and_then(|raw| raw.parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .unwrap_or(DEFAULT_MIGRATION_LOCK_TIMEOUT_SECS)
}

pub async fn build_migration_connection(database_url: &str) -> Result<PgConnection, PersistError> {
    connect_for_migration(database_url, migration_lock_timeout_secs()).await
}

async fn connect_for_migration(
    database_url: &str,
    lock_timeout_secs: u64,
) -> Result<PgConnection, PersistError> {
    let parsed: PgConnectOptions =
        database_url
            .parse()
            .map_err(|e: sqlx::Error| PersistError::Connect {
                url: redact_url(database_url),
                source: e,
            })?;

    let lock_timeout = format!("{lock_timeout_secs}s");
    let options = parsed.options([
        ("application_name", "claude-proxy-migrate"),
        ("statement_timeout", "0"),
        ("lock_timeout", lock_timeout.as_str()),
    ]);

    options.connect().await.map_err(|e| PersistError::Connect {
        url: redact_url(database_url),
        source: e,
    })
}

pub async fn build_pool(database_url: &str) -> Result<PgPool, PersistError> {
    build_pool_with_timeout(database_url, DEFAULT_ACQUIRE_TIMEOUT).await
}

pub async fn build_pool_with_timeout(
    database_url: &str,
    acquire_timeout: Duration,
) -> Result<PgPool, PersistError> {
    build_pool_with_mode(database_url, acquire_timeout, false).await
}

pub async fn build_read_only_pool(database_url: &str) -> Result<PgPool, PersistError> {
    build_read_only_pool_with_timeout(database_url, DEFAULT_ACQUIRE_TIMEOUT).await
}

pub async fn build_read_only_pool_with_timeout(
    database_url: &str,
    acquire_timeout: Duration,
) -> Result<PgPool, PersistError> {
    build_pool_with_mode(database_url, acquire_timeout, true).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolShape {
    pub max_connections: u32,
    pub acquire_timeout: Duration,
    pub statement_timeout: Duration,
    pub read_only: bool,
    pub application_name: &'static str,
}

const SINGLE_POOL_MAX_CONNECTIONS: u32 = 8;
const SINGLE_POOL_STATEMENT_TIMEOUT: Duration = Duration::from_secs(30);

impl PoolShape {
    fn single(acquire_timeout: Duration, read_only: bool) -> Self {
        Self {
            max_connections: SINGLE_POOL_MAX_CONNECTIONS,
            acquire_timeout,
            statement_timeout: SINGLE_POOL_STATEMENT_TIMEOUT,
            read_only,
            application_name: "claude-proxy",
        }
    }
}

pub fn connect_error(database_url: &str, source: sqlx::Error) -> PersistError {
    PersistError::Connect {
        url: redact_url(database_url),
        source,
    }
}

pub(crate) fn settings_named_by(database_url: &str) -> Vec<String> {
    let Ok(url) = url::Url::parse(database_url) else {
        return Vec::new();
    };
    url.query_pairs()
        .flat_map(|(key, value)| match key.strip_prefix("options") {
            Some("") => settings_in(&value),
            Some(name) => name
                .strip_prefix('[')
                .and_then(|name| name.strip_suffix(']'))
                .map(setting_name)
                .into_iter()
                .collect(),
            None => Vec::new(),
        })
        .collect()
}

fn settings_in(options: &str) -> Vec<String> {
    options
        .replace("\\ ", "_")
        .split_whitespace()
        .map(|word| {
            word.strip_prefix("--")
                .or_else(|| word.strip_prefix("-c"))
                .unwrap_or(word)
        })
        .filter_map(|setting| setting.split_once('='))
        .map(|(name, _)| setting_name(name))
        .collect()
}

fn setting_name(name: &str) -> String {
    name.to_ascii_lowercase().replace('-', "_")
}

pub fn shaped_connect_options(
    database_url: &str,
    shape: &PoolShape,
) -> Result<PgConnectOptions, PersistError> {
    let parsed: PgConnectOptions = database_url
        .parse()
        .map_err(|e: sqlx::Error| connect_error(database_url, e))?;
    let statement_timeout = format!("{}ms", shape.statement_timeout.as_millis());
    let mut settings = vec![
        ("application_name", shape.application_name),
        ("statement_timeout", statement_timeout.as_str()),
        ("idle_in_transaction_session_timeout", "60s"),
        ("lock_timeout", "5s"),
        ("jit", "off"),
        ("plan_cache_mode", "force_custom_plan"),
        // A commit returns once its WAL is written, not flushed: the writer
        // flushes within ~3x wal_writer_delay. A Postgres or OS crash can lose
        // that last fraction of a second of mike's writes, never corrupt them.
        // Migrations keep durable commits on their own connection.
        ("synchronous_commit", "off"),
    ];
    let named = settings_named_by(database_url);
    settings.retain(|(name, _)| !named.iter().any(|given| given == name));
    if shape.read_only {
        settings.push(("default_transaction_read_only", "on"));
    }
    Ok(parsed.options(settings).statement_cache_capacity(500))
}

pub fn shaped_pool_options(shape: &PoolShape) -> PgPoolOptions {
    PgPoolOptions::new()
        .max_connections(shape.max_connections.max(1))
        .min_connections(0)
        .acquire_timeout(shape.acquire_timeout)
        .acquire_slow_threshold(shape.acquire_timeout / 2)
        .idle_timeout(Some(Duration::from_secs(300)))
}

async fn build_pool_with_mode(
    database_url: &str,
    acquire_timeout: Duration,
    read_only: bool,
) -> Result<PgPool, PersistError> {
    let shape = PoolShape::single(acquire_timeout, read_only);
    let options = shaped_connect_options(database_url, &shape)?;
    let pool = shaped_pool_options(&shape)
        .connect_with(options)
        .await
        .map_err(|e| connect_error(database_url, e))?;

    require_server_version(&pool).await?;

    Ok(pool)
}

fn redact_url(raw: &str) -> String {
    let (scheme, rest) = match raw.split_once("://") {
        Some(pair) => pair,
        None => return raw.to_string(),
    };
    let sanitized_rest = match rest.split_once('@') {
        Some((_, host_part)) => format!("***@{host_part}"),
        None => rest.to_string(),
    };
    format!("{scheme}://{sanitized_rest}")
}

#[cfg(test)]
mod tests {
    use sqlx::Connection;

    use super::*;

    #[test]
    fn redact_url_masks_userinfo() {
        assert_eq!(
            redact_url("postgres://alice:hunter2@localhost:5432/proxy"),
            "postgres://***@localhost:5432/proxy"
        );
    }

    #[test]
    fn redact_url_preserves_when_no_credentials() {
        assert_eq!(
            redact_url("postgres://localhost:5432/proxy"),
            "postgres://localhost:5432/proxy"
        );
    }

    #[test]
    fn redact_url_preserves_unknown_scheme_layouts() {
        assert_eq!(redact_url("not a url"), "not a url");
    }

    const DEFAULT_SETTINGS: &str = "-c application_name=claude-proxy \
         -c statement_timeout=30000ms -c idle_in_transaction_session_timeout=60s \
         -c lock_timeout=5s -c jit=off -c plan_cache_mode=force_custom_plan \
         -c synchronous_commit=off";

    fn settings_for(query: &str, read_only: bool) -> anyhow::Result<String> {
        let shape = PoolShape::single(DEFAULT_ACQUIRE_TIMEOUT, read_only);
        let url = format!("postgres://localhost/proxy{query}");
        let options = shaped_connect_options(&url, &shape)?;
        Ok(options.get_options().unwrap_or_default().to_owned())
    }

    #[test]
    fn shaped_connect_options_url_without_options_gives_every_default() -> anyhow::Result<()> {
        assert_eq!(settings_for("", false)?, DEFAULT_SETTINGS);
        assert_eq!(settings_for("?sslmode=disable", false)?, DEFAULT_SETTINGS);
        Ok(())
    }

    #[test]
    fn shaped_connect_options_url_sets_a_default_keeps_the_url_value() -> anyhow::Result<()> {
        let others = DEFAULT_SETTINGS.replace(" -c lock_timeout=5s", "");
        for (query, given) in [
            ("?options[lock_timeout]=60s", "-c lock_timeout=60s"),
            ("?options=-c%20lock_timeout%3D60s", "-c lock_timeout=60s"),
            ("?options=-clock_timeout%3D60s", "-clock_timeout=60s"),
            ("?options=--lock-timeout%3D60s", "--lock-timeout=60s"),
        ] {
            assert_eq!(settings_for(query, false)?, format!("{given} {others}"));
        }
        Ok(())
    }

    #[test]
    fn shaped_connect_options_read_only_pool_stays_read_only_whatever_the_url_says()
    -> anyhow::Result<()> {
        let settings = settings_for("?options[default_transaction_read_only]=off", true)?;
        assert!(
            settings.ends_with(" -c default_transaction_read_only=on"),
            "got: {settings}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn build_pool_fails_on_unreachable_host() -> anyhow::Result<()> {
        let url = "postgres://proxy_test:proxy_test@127.0.0.1:1/claude_proxy_never";
        let result = build_pool_with_timeout(url, Duration::from_millis(200)).await;
        match result {
            Err(PersistError::Connect { url: redacted, .. }) => {
                assert!(!redacted.contains("proxy_test:proxy_test"));
                assert!(redacted.starts_with("postgres://"));
                Ok(())
            }
            Err(other) => anyhow::bail!("expected Connect, got {other:?}"),
            Ok(_) => anyhow::bail!("expected error, got pool"),
        }
    }

    #[tokio::test]
    async fn build_pool_applies_session_gucs() -> anyhow::Result<()> {
        let Some(db) = crate::store::persistence::test_support::acquire_ephemeral_db().await?
        else {
            return Ok(());
        };

        let pool = build_pool(&db.url_with_production_limits()?).await?;

        let app_name = sqlx::query_scalar!(r#"SELECT current_setting('application_name') AS "v!""#)
            .fetch_one(&pool)
            .await?;
        assert_eq!(app_name, "claude-proxy");

        let stmt_timeout =
            sqlx::query_scalar!(r#"SELECT current_setting('statement_timeout') AS "v!""#)
                .fetch_one(&pool)
                .await?;
        assert!(
            stmt_timeout == "30s" || stmt_timeout == "30000ms",
            "statement_timeout reported as {stmt_timeout:?} — expected 30s/30000ms"
        );

        let idle_tx = sqlx::query_scalar!(
            r#"SELECT current_setting('idle_in_transaction_session_timeout') AS "v!""#
        )
        .fetch_one(&pool)
        .await?;
        assert!(
            idle_tx == "1min" || idle_tx == "60s" || idle_tx == "60000ms",
            "idle_in_transaction_session_timeout reported as {idle_tx:?}"
        );

        let lock_timeout = sqlx::query_scalar!(r#"SELECT current_setting('lock_timeout') AS "v!""#)
            .fetch_one(&pool)
            .await?;
        assert!(
            lock_timeout == "5s" || lock_timeout == "5000ms",
            "lock_timeout reported as {lock_timeout:?} — expected 5s/5000ms"
        );

        let sync: String = sqlx::query_scalar("SELECT current_setting('synchronous_commit')")
            .fetch_one(&pool)
            .await?;
        assert_eq!(sync, "off", "pool commits do not wait for the WAL flush");

        pool.close().await;
        db.cleanup().await?;
        Ok(())
    }

    #[test]
    fn migration_lock_timeout_secs_defaults_when_unset() {
        assert_eq!(
            lock_timeout_secs_from(None),
            DEFAULT_MIGRATION_LOCK_TIMEOUT_SECS
        );
    }

    #[test]
    fn migration_lock_timeout_secs_honors_override() {
        assert_eq!(lock_timeout_secs_from(Some("42")), 42);
    }

    #[test]
    fn migration_lock_timeout_secs_ignores_zero_and_unparseable() {
        assert_eq!(
            lock_timeout_secs_from(Some("0")),
            DEFAULT_MIGRATION_LOCK_TIMEOUT_SECS
        );
        assert_eq!(
            lock_timeout_secs_from(Some("not-a-number")),
            DEFAULT_MIGRATION_LOCK_TIMEOUT_SECS
        );
    }

    #[tokio::test]
    async fn build_migration_connection_reports_patient_timeouts() -> anyhow::Result<()> {
        let Some(db) = crate::store::persistence::test_support::acquire_ephemeral_db().await?
        else {
            return Ok(());
        };

        let mut conn = connect_for_migration(&db.database_url, 91).await?;

        let app_name = sqlx::query_scalar!(r#"SELECT current_setting('application_name') AS "v!""#)
            .fetch_one(&mut conn)
            .await?;
        assert_eq!(app_name, "claude-proxy-migrate");

        let stmt_timeout =
            sqlx::query_scalar!(r#"SELECT current_setting('statement_timeout') AS "v!""#)
                .fetch_one(&mut conn)
                .await?;
        assert_eq!(
            stmt_timeout, "0",
            "migration connection must disable statement_timeout"
        );

        let lock_timeout = sqlx::query_scalar!(r#"SELECT current_setting('lock_timeout') AS "v!""#)
            .fetch_one(&mut conn)
            .await?;
        assert!(
            lock_timeout == "91s" || lock_timeout == "91000ms",
            "lock_timeout reported as {lock_timeout:?} — expected 91s/91000ms"
        );

        conn.close().await?;
        db.cleanup().await?;
        Ok(())
    }
}
