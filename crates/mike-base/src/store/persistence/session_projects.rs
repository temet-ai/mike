use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::PersistHandle;
use super::error::PersistError;
use super::project_state::Selection;

#[derive(Debug, Clone)]
pub struct SessionProjectAssignment {
    pub project_id: i64,
    pub project_uuid: Uuid,
    pub project_path: String,
    pub cwd: Option<String>,
}

#[derive(Debug)]
pub enum AssignSessionProjectError {
    UnknownSession,
    UnknownProject(Selection),
    Db(PersistError),
}

impl From<PersistError> for AssignSessionProjectError {
    fn from(error: PersistError) -> Self {
        Self::Db(error)
    }
}

impl From<sqlx::Error> for AssignSessionProjectError {
    fn from(error: sqlx::Error) -> Self {
        Self::Db(PersistError::Database(error))
    }
}

impl From<Selection> for AssignSessionProjectError {
    fn from(selection: Selection) -> Self {
        match selection {
            Selection::Db(error) => Self::Db(error),
            other => Self::UnknownProject(other),
        }
    }
}

pub async fn repoint_requests(
    tx: &mut Transaction<'_, Postgres>,
    session_id: i64,
    project_id: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE requests.requests SET project_id = $2
          WHERE session_id = $1 AND project_id IS DISTINCT FROM $2",
        session_id,
        project_id,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub async fn repoint_placed_requests(
    tx: &mut Transaction<'_, Postgres>,
    session_id: i64,
    project_id: i64,
) -> Result<u64, sqlx::Error> {
    let repointed = sqlx::query!(
        "UPDATE requests.requests AS placed SET project_id = $2
          WHERE placed.session_id = $1 AND placed.project_id IS DISTINCT FROM $2",
        session_id,
        project_id,
    )
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if repointed > 0 {
        tracing::info!(
            session_id,
            project_id,
            rows = repointed,
            "placement repointed request rows"
        );
    }
    Ok(repointed)
}

pub async fn repoint_project_copies(
    tx: &mut Transaction<'_, Postgres>,
    session_id: i64,
    project_id: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE memory.operator_turns SET project_id = $2
          WHERE session_id = $1 AND project_id IS DISTINCT FROM $2",
        session_id,
        project_id,
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query!(
        "UPDATE memory.lessons SET project_id = $2
          WHERE session_id = $1 AND project_id IS DISTINCT FROM $2",
        session_id,
        project_id,
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query!(
        "UPDATE workspace.session_registrations SET project_id = $2
          WHERE session_id = $1 AND project_id IS DISTINCT FROM $2",
        session_id,
        project_id,
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query!(
        "UPDATE workspace.coordination_events SET project_id = $2
          WHERE session_id = $1 AND project_id IS DISTINCT FROM $2",
        session_id,
        project_id,
    )
    .execute(&mut **tx)
    .await?;

    Ok(())
}

impl PersistHandle {
    pub async fn assign_session_project(
        &self,
        session_uuid: Uuid,
        project: &str,
    ) -> Result<SessionProjectAssignment, AssignSessionProjectError> {
        let state = self.select_project(project, self.host_machine()).await?;
        crate::metrics::time_db("assign_session_project", async move {
            let mut tx = self.pool.begin().await?;
            let session = sqlx::query!(
                "SELECT id, cwd, project_id FROM sessions.sessions
                  WHERE session_uuid = $1 FOR NO KEY UPDATE",
                session_uuid,
            )
            .fetch_optional(&mut *tx)
            .await?;
            let Some(session) = session else {
                tx.rollback().await?;
                return Err(AssignSessionProjectError::UnknownSession);
            };
            sqlx::query!(
                "UPDATE sessions.sessions
                    SET project_id = $2, project_resolution = 'operator', location_uuid = NULL
                  WHERE id = $1",
                session.id,
                state.id,
            )
            .execute(&mut *tx)
            .await?;
            if session.project_id != state.id {
                repoint_requests(&mut tx, session.id, state.id).await?;
                repoint_project_copies(&mut tx, session.id, state.id).await?;
            }
            tx.commit().await?;
            self.refresh_committed_place(session_uuid).await;
            Ok(SessionProjectAssignment {
                project_id: state.id,
                project_uuid: state.project_uuid,
                project_path: state.project_path,
                cwd: session.cwd,
            })
        })
        .await
    }
}
