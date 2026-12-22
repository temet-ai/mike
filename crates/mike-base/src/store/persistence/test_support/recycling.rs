use sqlx::{AssertSqlSafe, Connection as _, Executor, PgConnection};

use super::provisioning::{TEST_DB_PREFIX, close_logins, drop_database};
use super::url::replace_db_name;

const RECORD_TEMPLATE: &str = include_str!("recycling/record_template.sql");

const USED_RELATIONS: &str = include_str!("recycling/used_relations.sql");

const RESTORE_RELATIONS: &str = include_str!("recycling/restore_relations.sql");

const CONTENTS_TABLE: &str = "CREATE TABLE IF NOT EXISTS public.claude_proxy_test_contents
    (template text, relation text, contents jsonb, PRIMARY KEY (template, relation))";

const SPARE_MAX_AGE_MINUTES: i32 = 30;

const LEASE_ATTEMPTS: usize = 3;

const UNDEFINED_DATABASE: &str = "3D000";

pub async fn describe(conn: &mut PgConnection) -> anyhow::Result<String> {
    conn.execute(AssertSqlSafe(RECORD_TEMPLATE)).await?;
    Ok(
        sqlx::query_scalar("SELECT current_setting('mike.contents')")
            .fetch_one(conn)
            .await?,
    )
}

pub async fn record_contents(
    admin: &mut PgConnection,
    template_name: &str,
    contents: &str,
) -> anyhow::Result<()> {
    admin.execute(CONTENTS_TABLE).await?;
    sqlx::query(
        "WITH gone AS (
            DELETE FROM public.claude_proxy_test_contents
             WHERE template <> $1 AND template NOT IN (SELECT datname FROM pg_database))
         INSERT INTO public.claude_proxy_test_contents (template, relation, contents)
         SELECT $1, key, value FROM jsonb_each($2::jsonb)
         ON CONFLICT (template, relation) DO UPDATE SET contents = excluded.contents",
    )
    .bind(template_name)
    .bind(contents)
    .execute(admin)
    .await?;
    Ok(())
}

async fn recorded_contents(
    admin: &mut PgConnection,
    template_name: &str,
    relations: &[String],
) -> anyhow::Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(jsonb_object_agg(relation, contents)
                             FILTER (WHERE relation = ANY($2)), '{}')::text
           FROM public.claude_proxy_test_contents
          WHERE template = $1
         HAVING count(*) > 0",
    )
    .bind(template_name)
    .bind(relations)
    .fetch_optional(admin)
    .await?)
}

fn spare_prefix(template_name: &str) -> String {
    let fingerprint = template_name.rsplit('_').next().unwrap_or_default();
    format!("{TEST_DB_PREFIX}spare_{fingerprint}_")
}

pub async fn lease_spare(
    admin: &mut PgConnection,
    template_name: &str,
    db_name: &str,
) -> anyhow::Result<bool> {
    for _ in 0..LEASE_ATTEMPTS {
        let Some(spare) = find_spare(admin, template_name).await? else {
            return Ok(false);
        };
        match rename(admin, &spare, db_name).await {
            Ok(()) => return Ok(true),
            Err(sqlx::Error::Database(taken))
                if taken.code().as_deref() == Some(UNDEFINED_DATABASE) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(false)
}

async fn find_spare(
    admin: &mut PgConnection,
    template_name: &str,
) -> anyhow::Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT datname::text FROM pg_database
          WHERE starts_with(datname, $1)
            AND (pg_stat_file('base/' || oid || '/PG_VERSION', true)).modification
                > now() - make_interval(mins => $2)
          ORDER BY random() LIMIT 1",
    )
    .bind(spare_prefix(template_name))
    .bind(SPARE_MAX_AGE_MINUTES)
    .fetch_optional(admin)
    .await?)
}

async fn rename(admin: &mut PgConnection, from: &str, to: &str) -> Result<(), sqlx::Error> {
    let stmt = format!("ALTER DATABASE \"{from}\" RENAME TO \"{to}\"");
    admin.execute(AssertSqlSafe(stmt)).await.map(|_| ())
}

pub async fn recycle_or_drop(
    admin: &mut PgConnection,
    admin_url: &str,
    template_name: &str,
    db_name: &str,
) -> anyhow::Result<()> {
    close_logins(admin, db_name).await?;
    let own_name = db_name.trim_start_matches(TEST_DB_PREFIX);
    let used = format!("{TEST_DB_PREFIX}used_{own_name}");
    if rename(admin, db_name, &used).await.is_err() {
        return drop_database(admin, db_name).await;
    }
    let restored = restore(admin, admin_url, template_name, &used).await;
    if !matches!(restored, Ok(true)) {
        return drop_database(admin, &used).await;
    }
    let short_name: String = own_name.chars().take(16).collect();
    let spare = format!("{}{short_name}", spare_prefix(template_name));
    match rename(admin, &used, &spare).await {
        Ok(()) => Ok(()),
        Err(_) => drop_database(admin, &used).await,
    }
}

async fn restore(
    admin: &mut PgConnection,
    admin_url: &str,
    template_name: &str,
    used: &str,
) -> anyhow::Result<bool> {
    let mut conn = PgConnection::connect(&replace_db_name(admin_url, used)?).await?;
    let restored = restore_with(admin, &mut conn, template_name).await;
    conn.close().await?;
    restored
}

async fn restore_with(
    admin: &mut PgConnection,
    conn: &mut PgConnection,
    template_name: &str,
) -> anyhow::Result<bool> {
    let relations: Option<Vec<String>> = sqlx::query_scalar(AssertSqlSafe(USED_RELATIONS))
        .fetch_one(&mut *conn)
        .await?;
    let Some(relations) = relations else {
        return Ok(false);
    };
    let Some(contents) = recorded_contents(admin, template_name, &relations).await? else {
        return Ok(false);
    };
    restore_relations(conn, &relations, &contents).await?;
    Ok(true)
}

async fn restore_relations(
    conn: &mut PgConnection,
    relations: &[String],
    contents: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "SELECT set_config('mike.used', $1::text[]::text, false),
                set_config('mike.contents', $2, false)",
    )
    .bind(relations)
    .bind(contents)
    .execute(&mut *conn)
    .await?;
    conn.execute(AssertSqlSafe(RESTORE_RELATIONS)).await?;
    conn.execute("SELECT pg_stat_force_next_flush()").await?;
    conn.execute("SELECT pg_stat_reset()").await?;
    Ok(())
}

#[cfg(test)]
#[path = "recycling_tests.rs"]
mod tests;
