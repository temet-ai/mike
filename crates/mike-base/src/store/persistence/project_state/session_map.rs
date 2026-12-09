use std::sync::Arc;

use dashmap::DashMap;
use uuid::Uuid;

use crate::store::persistence::session_tree::{Admission, RequestPlace};
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Default)]
pub struct SessionPlaceMap(Arc<DashMap<String, RequestPlace>>);

impl SessionPlaceMap {
    pub fn get(&self, session: &str) -> Option<i64> {
        self.place(session).map(|place| place.project_id)
    }

    pub fn place(&self, session: &str) -> Option<RequestPlace> {
        self.0.get(session).map(|entry| *entry.value())
    }

    pub fn set(&self, session: String, project_id: i64) {
        self.set_place(
            session,
            RequestPlace {
                project_id,
                location_uuid: None,
            },
        );
    }

    pub fn set_place(&self, session: String, place: RequestPlace) {
        self.0.insert(session, place);
    }

    pub fn forget(&self, session: &str) {
        self.0.remove(session);
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn replace_all(&self, rows: Vec<(Uuid, RequestPlace)>) {
        self.0.clear();
        for (session, place) in rows {
            self.0.insert(session.to_string(), place);
        }
    }

    pub fn apply(&self, rows: Vec<(Uuid, Option<RequestPlace>)>) {
        for (session, place) in rows {
            match place {
                Some(place) => self.set_place(session.to_string(), place),
                None => self.forget(&session.to_string()),
            }
        }
    }
}

impl PersistHandle {
    pub async fn placed_session_projects(&self) -> Result<Vec<(Uuid, RequestPlace)>, PersistError> {
        Ok(sqlx::query!(
            r#"SELECT s.session_uuid, COALESCE(p.merged_into_id, p.id) AS "project_id!",
                      s.location_uuid
                 FROM sessions.sessions s JOIN projects.projects p ON p.id = s.project_id
                WHERE p.project_path <> $1"#,
            super::SENTINEL_PATH,
        )
        .fetch_all(self.pool())
        .await?
        .into_iter()
        .map(|row| {
            (
                row.session_uuid,
                RequestPlace {
                    project_id: row.project_id,
                    location_uuid: row.location_uuid,
                },
            )
        })
        .collect())
    }

    pub async fn session_projects_of(
        &self,
        sessions: &[Uuid],
    ) -> Result<Vec<(Uuid, Option<RequestPlace>)>, PersistError> {
        Ok(sqlx::query!(
            r#"SELECT s.session_uuid,
                      CASE WHEN p.project_path = $2 THEN NULL
                           ELSE COALESCE(p.merged_into_id, p.id) END AS project_id,
                      s.location_uuid
                 FROM sessions.sessions s JOIN projects.projects p ON p.id = s.project_id
                WHERE s.session_uuid = ANY($1)"#,
            sessions,
            super::SENTINEL_PATH,
        )
        .fetch_all(self.pool())
        .await?
        .into_iter()
        .map(|row| {
            (
                row.session_uuid,
                row.project_id.map(|project_id| RequestPlace {
                    project_id,
                    location_uuid: row.location_uuid,
                }),
            )
        })
        .collect())
    }
}

impl PersistHandle {
    pub fn session_place_map(&self) -> SessionPlaceMap {
        SessionPlaceMap::clone(&self.memo::<SessionPlaceMap>())
    }

    pub fn publish_admitted_place(&self, session: &str, admission: &Admission) {
        if admission.resolution == "unresolved" {
            return;
        }
        self.session_place_map()
            .set_place(session.to_owned(), RequestPlace::from(admission));
    }
}
