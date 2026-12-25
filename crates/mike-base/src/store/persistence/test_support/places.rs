use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, ConnectOptions as _, Executor as _, PgConnection};
use tokio::sync::Mutex;

pub type AdminLogin = Arc<Mutex<PgConnection>>;

pub const TEST_SERVER: Places = Places {
    key: 0x6d69_6b65,
    count: 8,
    wait: Duration::from_secs(600),
};

const QUEUE: i32 = 0;

const NOTICE_A_KILLED_TEST: (&str, &str) = ("client_connection_check_interval", "200ms");

#[derive(Debug, Clone, Copy)]
pub struct Places {
    pub key: i32,
    pub count: i32,
    pub wait: Duration,
}

pub async fn connect_admin(admin_url: &str) -> anyhow::Result<PgConnection> {
    let options: PgConnectOptions = admin_url.parse()?;
    Ok(options
        .application_name(&process_name())
        .options([NOTICE_A_KILLED_TEST])
        .connect()
        .await?)
}

pub fn process_name() -> String {
    format!("mike-test-{}", std::process::id())
}

fn gave_up_waiting(refused: &sqlx::Error) -> bool {
    refused
        .as_database_error()
        .and_then(|error| error.code())
        .is_some_and(|code| matches!(&*code, "P0001" | "55P03"))
}

impl Places {
    pub async fn take(self, admin: &mut PgConnection) -> anyhow::Result<()> {
        let Err(refused) = admin.execute(AssertSqlSafe(self.take_statement())).await else {
            return Ok(());
        };
        if !gave_up_waiting(&refused) {
            return Err(refused.into());
        }
        let holders = self.holders(admin).await?;
        Err(refused).with_context(|| {
            format!(
                "no place on the test server came free within {:?}; all {} are held by: {holders}",
                self.wait, self.count
            )
        })
    }

    fn take_statement(self) -> String {
        let Self { key, count, wait } = self;
        let wait = wait.as_millis();
        format!(
            "DO $$
             DECLARE
               give_up timestamptz := clock_timestamp() + interval '{wait} milliseconds';
             BEGIN
               PERFORM set_config('lock_timeout', '{wait}ms', true);
               PERFORM pg_advisory_lock({key}, {QUEUE});
               LOOP
                 FOR place IN 1..{count} LOOP
                   IF pg_try_advisory_lock({key}, place) THEN
                     PERFORM pg_advisory_unlock({key}, {QUEUE});
                     RETURN;
                   END IF;
                 END LOOP;
                 EXIT WHEN clock_timestamp() > give_up;
                 PERFORM pg_sleep(0.002);
               END LOOP;
               PERFORM pg_advisory_unlock({key}, {QUEUE});
               RAISE EXCEPTION 'every place is still held';
             END $$"
        )
    }

    async fn holders(self, admin: &mut PgConnection) -> anyhow::Result<String> {
        let holders: Option<String> = sqlx::query_scalar(
            "SELECT string_agg(coalesce(nullif(a.application_name, ''), 'server process ' || a.pid), ', '
                               ORDER BY a.backend_start)
               FROM pg_locks l JOIN pg_stat_activity a USING (pid)
              WHERE l.locktype = 'advisory' AND l.granted
                AND l.classid = $1::int4::oid AND l.objid BETWEEN 1::oid AND $2::int4::oid",
        )
        .bind(self.key)
        .bind(self.count)
        .fetch_one(admin)
        .await?;
        Ok(holders.unwrap_or_else(|| "none".to_owned()))
    }
}

#[cfg(test)]
#[path = "places_tests.rs"]
mod tests;
