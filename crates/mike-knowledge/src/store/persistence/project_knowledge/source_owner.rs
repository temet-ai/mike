use std::fmt;

use uuid::Uuid;

use crate::store::persistence::PersistError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceOwner {
    Location(Uuid),
    Machine(Uuid),
}

impl SourceOwner {
    pub fn uuid(self) -> Uuid {
        match self {
            Self::Location(uuid) | Self::Machine(uuid) => uuid,
        }
    }

    pub fn kind(self) -> &'static str {
        match self {
            Self::Location(_) => "location",
            Self::Machine(_) => "machine",
        }
    }
}

impl fmt::Display for SourceOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.kind(), self.uuid())
    }
}

impl crate::store::persistence::knowledge_repo::KnowledgeDb<'_> {
    pub async fn stored_source_root(
        self,
        owner: SourceOwner,
        name: &str,
    ) -> Result<Option<String>, PersistError> {
        let (location, machine) = match owner {
            SourceOwner::Location(uuid) => (Some(uuid), None),
            SourceOwner::Machine(uuid) => (None, Some(uuid)),
        };
        Ok(sqlx::query_scalar(
            "SELECT root_path FROM memory.knowledge_sources
              WHERE name = $3 AND (location_uuid = $1 OR machine_uuid = $2)",
        )
        .bind(location)
        .bind(machine)
        .bind(name)
        .fetch_optional(self.pool())
        .await?)
    }
}
