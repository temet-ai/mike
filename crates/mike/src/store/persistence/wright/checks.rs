use super::{CheckRow, NewCheck};
use crate::store::persistence::PersistError;

impl crate::store::persistence::web_repo::WebDb<'_> {
    pub(crate) async fn list_wright_checks(self) -> Result<Vec<CheckRow>, PersistError> {
        Ok(sqlx::query_as!(
            CheckRow,
            r#"SELECT name AS "name!", source AS "source!", cadence AS "cadence!",
                      expects AS "expects!", probe AS "probe!", query AS "query?",
                      params AS "params!", enabled AS "enabled!",
                      created_at AS "created_at!", updated_at AS "updated_at!"
                 FROM wright.checks
                ORDER BY name"#,
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub(crate) async fn enabled_wright_checks(
        self,
        cadences: &[String],
        fed: bool,
    ) -> Result<Vec<CheckRow>, PersistError> {
        Ok(sqlx::query_as!(
            CheckRow,
            r#"SELECT c.name AS "name!", c.source AS "source!", c.cadence AS "cadence!",
                      c.expects AS "expects!", c.probe AS "probe!", c.query AS "query?",
                      c.params AS "params!", c.enabled AS "enabled!",
                      c.created_at AS "created_at!", c.updated_at AS "updated_at!"
                 FROM wright.checks c
                 LEFT JOIN LATERAL (
                     SELECT r.finished_at
                       FROM wright.check_runs r
                      WHERE r.check_name = c.name AND r.subject IS NULL AND r.outcome <> 'unknown'
                      ORDER BY r.finished_at DESC
                      LIMIT 1
                 ) whole ON c.cadence = 'event'
                WHERE c.enabled
                  AND c.cadence = ANY($1)
                  AND (c.cadence <> 'event'
                       OR NOT $2
                       OR whole.finished_at IS NULL
                       OR whole.finished_at < now() - interval '1 hour'
                       OR EXISTS (SELECT 1 FROM wright.problems p
                                   WHERE p.check_name = c.name AND p.state = 'open')
                       OR EXISTS (SELECT 1 FROM wright.check_runs r
                                   WHERE r.check_name = c.name AND r.outcome = 'unknown'
                                     AND r.finished_at > whole.finished_at))
                ORDER BY c.name"#,
            cadences,
            fed,
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub(crate) async fn woken_wright_checks(self) -> Result<Vec<CheckRow>, PersistError> {
        Ok(sqlx::query_as!(
            CheckRow,
            r#"SELECT name AS "name!", source AS "source!", cadence AS "cadence!",
                      expects AS "expects!", probe AS "probe!", query AS "query?",
                      params AS "params!", enabled AS "enabled!",
                      created_at AS "created_at!", updated_at AS "updated_at!"
                 FROM wright.checks
                WHERE enabled AND (cadence = 'event' OR params ? 'wakes')
                ORDER BY name"#,
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub(crate) async fn wright_check(self, name: &str) -> Result<Option<CheckRow>, PersistError> {
        Ok(sqlx::query_as!(
            CheckRow,
            r#"SELECT name AS "name!", source AS "source!", cadence AS "cadence!",
                      expects AS "expects!", probe AS "probe!", query AS "query?",
                      params AS "params!", enabled AS "enabled!",
                      created_at AS "created_at!", updated_at AS "updated_at!"
                 FROM wright.checks
                WHERE name = $1"#,
            name,
        )
        .fetch_optional(self.pool())
        .await?)
    }

    pub(crate) async fn insert_wright_check(
        self,
        check: &NewCheck,
    ) -> Result<Option<CheckRow>, PersistError> {
        Ok(sqlx::query_as!(
            CheckRow,
            r#"INSERT INTO wright.checks (name, source, cadence, expects, probe, query, params, enabled)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
               ON CONFLICT (name) DO NOTHING
               RETURNING name AS "name!", source AS "source!", cadence AS "cadence!",
                         expects AS "expects!", probe AS "probe!", query AS "query?",
                         params AS "params!", enabled AS "enabled!",
                         created_at AS "created_at!", updated_at AS "updated_at!""#,
            check.name,
            check.source,
            check.cadence,
            check.expects,
            check.probe,
            check.query,
            check.params,
            check.enabled,
        )
        .fetch_optional(self.pool())
        .await?)
    }

    pub(crate) async fn replace_wright_check(
        self,
        check: &NewCheck,
    ) -> Result<Option<CheckRow>, PersistError> {
        Ok(sqlx::query_as!(
            CheckRow,
            r#"UPDATE wright.checks
                  SET source = $2, cadence = $3, expects = $4, query = $5, params = $6,
                      enabled = $7, updated_at = now()
                WHERE name = $1
               RETURNING name AS "name!", source AS "source!", cadence AS "cadence!",
                         expects AS "expects!", probe AS "probe!", query AS "query?",
                         params AS "params!", enabled AS "enabled!",
                         created_at AS "created_at!", updated_at AS "updated_at!""#,
            check.name,
            check.source,
            check.cadence,
            check.expects,
            check.query,
            check.params,
            check.enabled,
        )
        .fetch_optional(self.pool())
        .await?)
    }

    pub(crate) async fn delete_wright_check(self, name: &str) -> Result<bool, PersistError> {
        let deleted = sqlx::query_scalar!(
            r#"DELETE FROM wright.checks WHERE name = $1 RETURNING name AS "name!""#,
            name,
        )
        .fetch_optional(self.pool())
        .await?;
        Ok(deleted.is_some())
    }
}
