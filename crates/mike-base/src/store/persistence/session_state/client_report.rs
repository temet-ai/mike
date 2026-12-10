use uuid::Uuid;

use crate::session_state::FirstSight;
use crate::session_state::contexts::{ClientCause, ClientEvent, ContextRow, Reporter};
use crate::store::persistence::session_tree::{SightedVia, admit};
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartSource {
    Startup,
    Resume,
    Fork,
    Clear,
}

impl StartSource {
    pub fn parent_via(self) -> Option<&'static str> {
        match self {
            StartSource::Startup => None,
            StartSource::Resume => Some("resume"),
            StartSource::Fork => Some("fork"),
            StartSource::Clear => Some("clear"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientStart {
    pub source: StartSource,
    pub continues: Option<Uuid>,
    pub permission_mode: Option<String>,
}

impl PersistHandle {
    pub async fn admit_reported_session(
        &self,
        session: Uuid,
        first: FirstSight,
    ) -> Result<i64, PersistError> {
        let sighting = self
            .sighting(session, SightedVia::ClientReport)?
            .with_first_sight(first);
        let mut conn = self.pool.acquire().await?;
        Ok(admit(&mut conn, &sighting).await?.session_id)
    }

    pub async fn record_client_start(
        &self,
        session: Uuid,
        start: &ClientStart,
    ) -> Result<i64, PersistError> {
        let continues = start
            .continues
            .filter(|parent| start.source.parent_via().is_some() && *parent != session);
        let first = FirstSight {
            permission_mode: start.permission_mode.clone(),
            parent_hint: continues,
            ..FirstSight::default()
        };
        let session_id = self.admit_reported_session(session, first).await?;
        if let (Some(via), Some(parent)) = (start.source.parent_via(), continues) {
            self.link_parent(session_id, parent, via).await?;
        }
        Ok(session_id)
    }

    async fn link_parent(
        &self,
        session_id: i64,
        parent: Uuid,
        via: &'static str,
    ) -> Result<(), PersistError> {
        sqlx::query(
            "UPDATE sessions.sessions s
                SET parent_session_id = coalesce(s.parent_session_id, p.id),
                    parent_via = coalesce(s.parent_via, $3)
               FROM sessions.sessions p
              WHERE s.id = $1
                AND p.session_uuid = $2
                AND p.id <> s.id
                AND (s.parent_session_id IS NULL OR s.parent_session_id = p.id)
                AND s.parent_via IS NULL",
        )
        .bind(session_id)
        .bind(parent)
        .bind(via)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn record_client_context(
        &self,
        session: Uuid,
        cause: ClientCause,
        event: ClientEvent,
    ) -> Result<Option<ContextRow>, PersistError> {
        let session_id = self
            .admit_reported_session(session, FirstSight::default())
            .await?;
        self.record_context_start(session_id, cause, Reporter::Tether, event)
            .await
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct ClientProject {
    pub uuid: Uuid,
    pub id: i64,
    pub root_path: Option<String>,
}

impl PersistHandle {
    pub async fn client_project(
        &self,
        session: Uuid,
    ) -> Result<Option<ClientProject>, PersistError> {
        Ok(sqlx::query_as::<_, ClientProject>(
            "SELECT p.project_uuid AS uuid, p.id, l.root_path
               FROM sessions.sessions s
               JOIN projects.projects own ON own.id = s.project_id
               JOIN projects.projects p ON p.id = coalesce(own.merged_into_id, own.id)
               LEFT JOIN projects.locations l ON l.location_uuid = s.location_uuid
              WHERE s.session_uuid = $1
                AND s.project_id <> projects.sentinel_id()",
        )
        .bind(session)
        .fetch_optional(&self.pool)
        .await?)
    }
}
