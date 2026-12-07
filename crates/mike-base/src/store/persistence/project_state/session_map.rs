use std::sync::Arc;

use dashmap::DashMap;
use uuid::Uuid;

use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Default)]
pub struct SessionProjectMap(Arc<DashMap<String, i64>>);

impl SessionProjectMap {
    pub fn get(&self, session: &str) -> Option<i64> {
        self.0.get(session).map(|entry| *entry.value())
    }

    pub fn set(&self, session: String, project_id: i64) {
        self.0.insert(session, project_id);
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

    pub fn replace_all(&self, rows: Vec<(Uuid, i64)>) {
        self.0.clear();
        for (session, project) in rows {
            self.0.insert(session.to_string(), project);
        }
    }

    pub fn apply(&self, rows: Vec<(Uuid, Option<i64>)>) {
        for (session, project) in rows {
            match project {
                Some(project) => self.set(session.to_string(), project),
                None => self.forget(&session.to_string()),
            }
        }
    }
}

impl PersistHandle {
    pub async fn placed_session_projects(&self) -> Result<Vec<(Uuid, i64)>, PersistError> {
        Ok(sqlx::query!(
            r#"SELECT s.session_uuid, COALESCE(p.merged_into_id, p.id) AS "project_id!"
                 FROM sessions.sessions s JOIN projects.projects p ON p.id = s.project_id
                WHERE p.project_path <> $1"#,
            super::SENTINEL_PATH,
        )
        .fetch_all(self.pool())
        .await?
        .into_iter()
        .map(|row| (row.session_uuid, row.project_id))
        .collect())
    }

    pub async fn session_projects_of(
        &self,
        sessions: &[Uuid],
    ) -> Result<Vec<(Uuid, Option<i64>)>, PersistError> {
        Ok(sqlx::query!(
            r#"SELECT s.session_uuid,
                      CASE WHEN p.project_path = $2 THEN NULL
                           ELSE COALESCE(p.merged_into_id, p.id) END AS project_id
                 FROM sessions.sessions s JOIN projects.projects p ON p.id = s.project_id
                WHERE s.session_uuid = ANY($1)"#,
            sessions,
            super::SENTINEL_PATH,
        )
        .fetch_all(self.pool())
        .await?
        .into_iter()
        .map(|row| (row.session_uuid, row.project_id))
        .collect())
    }
}
