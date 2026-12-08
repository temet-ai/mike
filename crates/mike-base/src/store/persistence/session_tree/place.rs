use serde::Serialize;
use uuid::Uuid;

use super::admit::{Admission, Sighting};
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RequestPlace {
    pub project_id: i64,
    pub location_uuid: Option<Uuid>,
}

impl From<&Admission> for RequestPlace {
    fn from(admission: &Admission) -> Self {
        Self {
            project_id: admission.project_id,
            location_uuid: admission.location_uuid,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionPlace {
    pub session_id: i64,
    pub session_uuid: Uuid,
    pub machine_uuid: Option<Uuid>,
    pub machine_name: Option<String>,
    pub location_uuid: Option<Uuid>,
    pub root_path: Option<String>,
    pub project_id: i64,
    pub project_uuid: Uuid,
    pub resolution: String,
}

impl SessionPlace {
    pub fn request_place(&self) -> RequestPlace {
        RequestPlace {
            project_id: self.project_id,
            location_uuid: self.location_uuid,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRef {
    Id(i64),
    Uuid(Uuid),
}

impl PersistHandle {
    pub async fn session_place(
        &self,
        session: SessionRef,
    ) -> Result<Option<SessionPlace>, PersistError> {
        let id = match session {
            SessionRef::Id(id) => id,
            SessionRef::Uuid(uuid) => {
                let found = sqlx::query_scalar!(
                    "SELECT id FROM sessions.sessions WHERE session_uuid = $1",
                    uuid,
                )
                .fetch_optional(self.pool())
                .await?;
                let Some(id) = found else {
                    return Ok(None);
                };
                id
            }
        };
        Ok(self.session_places(&[id]).await?.into_iter().next())
    }

    pub async fn session_places(
        &self,
        sessions: &[i64],
    ) -> Result<Vec<SessionPlace>, PersistError> {
        Ok(sqlx::query_as!(
            SessionPlace,
            r#"SELECT session_id AS "session_id!", session_uuid AS "session_uuid!",
                      machine_uuid, machine_name, location_uuid, root_path,
                      project_id AS "project_id!", project_uuid AS "project_uuid!",
                      project_resolution AS "resolution!"
                 FROM sessions.session_places
                WHERE session_id = ANY($1)
                ORDER BY session_id"#,
            sessions,
        )
        .fetch_all(self.pool())
        .await?)
    }
}

pub async fn follow_location_machine(
    tx: &mut sqlx::PgConnection,
    session_id: i64,
) -> Result<(), PersistError> {
    sqlx::query!(
        "UPDATE sessions.sessions s
            SET machine_uuid = l.machine_uuid
           FROM projects.locations l
          WHERE s.id = $1 AND l.location_uuid = s.location_uuid
            AND s.machine_uuid IS DISTINCT FROM l.machine_uuid",
        session_id,
    )
    .execute(tx)
    .await?;
    Ok(())
}

pub async fn place_admitted(
    persist: &PersistHandle,
    admission: Admission,
    sighting: &Sighting,
) -> Admission {
    let Some(cwd) = sighting.cwd.as_deref() else {
        return admission;
    };
    if !admission.needs_placement() {
        return admission;
    }
    if let Err(error) = persist.place_session(sighting.session_uuid, cwd).await {
        tracing::warn!(
            session_id = %sighting.session_uuid,
            cwd,
            %error,
            "the session was admitted but could not be placed; the next sighting with a cwd places it"
        );
        return admission;
    }
    reread_place(persist, admission).await
}

async fn reread_place(persist: &PersistHandle, admission: Admission) -> Admission {
    match persist
        .session_place(SessionRef::Id(admission.session_id))
        .await
    {
        Ok(Some(place)) => Admission {
            session_id: admission.session_id,
            project_id: place.project_id,
            machine_uuid: place.machine_uuid,
            location_uuid: place.location_uuid,
            root_path: place.root_path,
            resolution: place.resolution,
            created: admission.created,
        },
        Ok(None) => admission,
        Err(error) => {
            tracing::warn!(
                session_id = admission.session_id,
                %error,
                "the placed session's place could not be read"
            );
            admission
        }
    }
}
