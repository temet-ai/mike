use sqlx::PgConnection;
use uuid::Uuid;

use crate::store::persistence::{PersistError, PersistHandle};

impl PersistHandle {
    pub async fn copy_runtime_session_facts(
        connection: &mut PgConnection,
        session_id: i64,
    ) -> Result<bool, PersistError> {
        let copied = sqlx::query!(
            "UPDATE sessions.sessions s
                SET client         = coalesce(f.runtime, s.client),
                    client_version = coalesce(f.source_version, s.client_version),
                    model          = coalesce(f.observed_model, f.requested_model, s.model),
                    context_window = coalesce(f.context_window::integer, s.context_window)
               FROM runtime.session_facts f
              WHERE s.id = $1
                AND f.session_id = s.id
                AND (s.client, s.client_version, s.model, s.context_window)
                    IS DISTINCT FROM (
                        coalesce(f.runtime, s.client),
                        coalesce(f.source_version, s.client_version),
                        coalesce(f.observed_model, f.requested_model, s.model),
                        coalesce(f.context_window::integer, s.context_window))",
            session_id,
        )
        .execute(connection)
        .await?;
        Ok(copied.rows_affected() > 0)
    }

    pub async fn fill_client_version<'e, E>(
        executor: E,
        session_uuid: Uuid,
        version: &str,
    ) -> Result<bool, PersistError>
    where
        E: sqlx::PgExecutor<'e>,
    {
        let filled = sqlx::query!(
            "UPDATE sessions.sessions
                SET client_version = $2
              WHERE session_uuid = $1
                AND client_version IS NULL",
            session_uuid,
            version,
        )
        .execute(executor)
        .await?;
        Ok(filled.rows_affected() > 0)
    }
}
