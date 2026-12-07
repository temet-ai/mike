use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::invalid;
use crate::store::persistence::PersistError;

#[derive(Deserialize)]
pub struct SourceInput {
    pub location_uuid: Uuid,
    pub name: String,
    pub root_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineSourceInput {
    pub machine_uuid: Uuid,
    pub name: String,
    pub root_path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisteredSource {
    pub source_uuid: Uuid,
    pub generation: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
}

impl std::fmt::Display for SourceOwner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Location(uuid) => write!(f, "location {uuid}"),
            Self::Machine(uuid) => write!(f, "machine {uuid}"),
        }
    }
}

#[derive(Deserialize, Serialize)]
pub struct DocumentInput {
    pub relative_path: String,
    pub title: String,
    pub body: String,
    pub content_hash: String,
    pub kind: String,
    pub status: String,
    pub metadata: Value,
}

#[derive(Deserialize)]
pub struct ScanInput {
    pub generation: i64,
    pub documents: Vec<DocumentInput>,
}

impl ScanInput {
    fn validate(&self) -> Result<(), PersistError> {
        let mut paths = std::collections::HashSet::new();
        for doc in &self.documents {
            let path = std::path::Path::new(&doc.relative_path);
            if doc.relative_path.is_empty()
                || path.is_absolute()
                || path
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
                || !paths.insert(&doc.relative_path)
            {
                return Err(invalid(
                    "Scan contains an invalid or duplicate relative path",
                ));
            }
            let hash = Sha256::digest(doc.body.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            if hash != doc.content_hash || !doc.metadata.is_object() {
                return Err(invalid("Document hash or metadata is invalid"));
            }
        }
        Ok(())
    }
}

impl crate::store::persistence::knowledge_repo::KnowledgeDb<'_> {
    pub async fn ingest_knowledge_scan(
        self,
        source: Uuid,
        input: &ScanInput,
    ) -> Result<Value, PersistError> {
        input.validate()?;
        let mut tx = self.pool().begin().await?;
        let generation: i64 = sqlx::query_scalar(
            "SELECT generation FROM memory.knowledge_sources WHERE source_uuid = $1 FOR UPDATE",
        )
        .bind(source)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| invalid("Unknown knowledge source"))?;
        if generation != input.generation {
            return Err(invalid("Scan generation conflict; rescan before retrying"));
        }
        let docs = serde_json::to_value(&input.documents)?;
        sqlx::query!(
            "INSERT INTO memory.knowledge_documents(source_uuid, relative_path)
             SELECT $1, x.relative_path FROM jsonb_to_recordset($2) AS x(relative_path text)
             ON CONFLICT(source_uuid, relative_path) DO UPDATE SET deleted_at = NULL
             WHERE memory.knowledge_documents.deleted_at IS NOT NULL",
            source,
            &docs
        )
        .execute(&mut *tx)
        .await?;
        let changed = sqlx::query_file!(
            "src/store/persistence/project_knowledge/ingest.sql",
            source,
            &docs
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        sqlx::query!(
            "UPDATE memory.knowledge_documents SET deleted_at = now()
             WHERE source_uuid = $1 AND deleted_at IS NULL AND NOT EXISTS
             (SELECT 1 FROM jsonb_to_recordset($2) AS x(relative_path text)
              WHERE x.relative_path = memory.knowledge_documents.relative_path)",
            source,
            &docs
        )
        .execute(&mut *tx)
        .await?;
        complete_scan(&mut tx, source).await?;
        tx.commit().await?;
        Ok(serde_json::json!({"generation": generation + 1,
            "documents": input.documents.len(), "revisions_written": changed}))
    }
}

impl crate::store::persistence::knowledge_repo::KnowledgeDb<'_> {
    /// Records the fingerprint of the document set an ingest produced at
    /// `generation`, so a later scan of the same set can skip the ingest.
    pub async fn record_scan_fingerprint(
        self,
        source: Uuid,
        generation: i64,
        fingerprint: &str,
    ) -> Result<(), PersistError> {
        sqlx::query!(
            "UPDATE memory.knowledge_sources
                SET scan_fingerprint = $3, scan_fingerprint_generation = $2
              WHERE source_uuid = $1 AND generation = $2",
            source,
            generation,
            fingerprint
        )
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Whether the source's last recorded ingest, at `generation`, had this
    /// fingerprint.
    pub async fn scan_fingerprint_matches(
        self,
        source: Uuid,
        generation: i64,
        fingerprint: &str,
    ) -> Result<bool, PersistError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (
                 SELECT 1 FROM memory.knowledge_sources
                  WHERE source_uuid = $1
                    AND scan_fingerprint_generation = $2
                    AND scan_fingerprint = $3) AS "matches!""#,
            source,
            generation,
            fingerprint
        )
        .fetch_one(self.pool())
        .await?)
    }
}

async fn complete_scan(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    source: Uuid,
) -> Result<(), PersistError> {
    sqlx::query!(
        "UPDATE memory.knowledge_sources SET generation = generation + 1,
            last_scan_at = now() WHERE source_uuid = $1",
        source
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE projects.locations SET last_seen = now()
            FROM memory.knowledge_sources s WHERE s.source_uuid = $1
              AND projects.locations.location_uuid = s.location_uuid",
        source
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}
