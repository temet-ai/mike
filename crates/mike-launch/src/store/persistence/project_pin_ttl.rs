use super::PersistError;
use super::meta;
use crate::store::persistence::project_state::{ProjectState, Selection};
use crate::store::persistence::session_tree::{SightedVia, admit};

impl crate::store::persistence::launch_repo::LaunchDb<'_> {
    pub async fn pin_session(self, session_id: &str) -> Result<(), PersistError> {
        crate::metrics::time_db("pin_session", async move {
            let db_id = self.find_session_id(session_id).await?;
            sqlx::query!(
                "UPDATE sessions.sessions
                 SET pinned = TRUE,
                     pin_created_at = COALESCE(pin_created_at, NOW())
                 WHERE id = $1",
                db_id,
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }
    pub async fn unpin_session(self, session_db_id: i64) -> Result<(), PersistError> {
        crate::metrics::time_db("unpin_session", async move {
            sqlx::query!(
                "UPDATE sessions.sessions
                 SET pinned = FALSE, pin_created_at = NULL
                 WHERE id = $1",
                session_db_id,
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }
    pub async fn set_session_ttl(
        self,
        session_id: &str,
        ttl: Option<std::time::Duration>,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("set_session_ttl", async move {
            let db_id = self.find_session_id(session_id).await?;
            let ttl_pg: Option<sqlx::postgres::types::PgInterval> =
                ttl.map(|d| sqlx::postgres::types::PgInterval {
                    months: 0,
                    days: 0,
                    microseconds: d.as_micros() as i64,
                });
            let has_ttl = ttl_pg.is_some();
            sqlx::query!(
                "UPDATE sessions.sessions
                 SET ttl_override = $2,
                     ttl_override_set_at = CASE WHEN $3 THEN NOW() ELSE NULL END
                 WHERE id = $1",
                db_id,
                ttl_pg as Option<sqlx::postgres::types::PgInterval>,
                has_ttl,
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }
    pub async fn pin_project(
        self,
        selector: &str,
        pinned: bool,
    ) -> Result<ProjectState, Selection> {
        let id = self
            .select_project_id(selector, self.host_machine())
            .await?;
        sqlx::query!(
            "UPDATE projects.projects
                SET pinned = $2,
                    pin_created_at = CASE WHEN $2 THEN COALESCE(pin_created_at, NOW()) END
              WHERE id = $1",
            id,
            pinned,
        )
        .execute(&self.pool)
        .await?;
        self.project_state(id)
            .await?
            .ok_or(Selection::Unknown { near: vec![] })
    }
    pub async fn set_project_ttl(
        self,
        selector: &str,
        ttl: Option<std::time::Duration>,
    ) -> Result<ProjectState, Selection> {
        let id = self
            .select_project_id(selector, self.host_machine())
            .await?;
        sqlx::query!(
            "UPDATE projects.projects
                SET ttl_override = $2::interval,
                    ttl_override_set_at = CASE WHEN $2::interval IS NULL THEN NULL ELSE NOW() END
              WHERE id = $1",
            id,
            ttl as _,
        )
        .execute(&self.pool)
        .await?;
        self.project_state(id)
            .await?
            .ok_or(Selection::Unknown { near: vec![] })
    }
    pub async fn effective_ttl_for_session(
        self,
        session_db_id: i64,
        default_ttl: std::time::Duration,
    ) -> Result<std::time::Duration, PersistError> {
        crate::metrics::time_db("effective_ttl_for_session", async move {
            let interval = sqlx::query_scalar!(
                r#"SELECT COALESCE(s.ttl_override, p.ttl_override) AS "ttl?"
                 FROM sessions.sessions s
                 LEFT JOIN projects.projects p ON p.id = s.project_id
                 WHERE s.id = $1"#,
                session_db_id,
            )
            .fetch_optional(&self.pool)
            .await?;
            let ttl_str = interval.flatten().and_then(meta::pg_interval_to_humantime);
            match ttl_str {
                Some(s) => Ok(crate::store::retention::RetentionPolicy::parse_duration(&s)),
                None => Ok(default_ttl),
            }
        })
        .await
    }
    #[cfg(any(test, feature = "test-seams"))]
    pub async fn effective_pinned_for_session(
        self,
        session_db_id: i64,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("effective_pinned_for_session", async move {
            let pinned = sqlx::query_scalar!(
                r#"SELECT (s.pinned OR COALESCE(p.pinned, FALSE)) AS "pinned!"
                 FROM sessions.sessions s
                 LEFT JOIN projects.projects p ON p.id = s.project_id
                 WHERE s.id = $1"#,
                session_db_id,
            )
            .fetch_optional(&self.pool)
            .await?;
            Ok(pinned.unwrap_or(false))
        })
        .await
    }
    pub async fn ensure_session_exists(self, session_id: &str) -> Result<i64, PersistError> {
        self.cached_session_or_ensure(session_id, self.insert_or_find_session(session_id))
            .await
    }

    async fn insert_or_find_session(self, session_id: &str) -> Result<i64, PersistError> {
        crate::metrics::time_db("ensure_session_exists", async move {
            let sighting = self.sighting_of(session_id, SightedVia::Notebook)?;
            let mut conn = self.pool.acquire().await?;
            Ok(admit(&mut conn, &sighting).await?.session_id)
        })
        .await
    }

    pub async fn find_session_id(self, session_id: &str) -> Result<i64, PersistError> {
        self.resolve_session_db_id(session_id)
            .await?
            .ok_or_else(|| PersistError::SessionNotFound(session_id.to_owned()))
    }
}

#[cfg(test)]
#[path = "project_pin_ttl_db_tests.rs"]
mod db_tests;
