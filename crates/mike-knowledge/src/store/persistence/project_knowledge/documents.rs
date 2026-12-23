use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;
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

#[cfg(test)]
#[path = "documents_tests.rs"]
mod tests;

const MAX_METADATA_BYTES: usize = 32 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
pub struct DocumentInput<Metadata = Value> {
    pub relative_path: String,
    pub title: String,
    pub body: String,
    pub content_hash: String,
    pub kind: String,
    pub status: String,
    pub metadata: Metadata,
}

#[derive(Deserialize)]
#[serde(try_from = "UnreadScan")]
pub struct ScanInput {
    pub generation: i64,
    pub documents: Vec<DocumentInput>,
}

#[derive(Deserialize)]
struct UnreadScan {
    generation: i64,
    documents: Vec<DocumentInput<Box<RawValue>>>,
}

impl UnreadScan {
    fn read(self, max_metadata_bytes: usize) -> Result<ScanInput, String> {
        let metadata_bytes: usize = self
            .documents
            .iter()
            .map(|document| document.metadata.get().len())
            .sum();
        if metadata_bytes > max_metadata_bytes {
            return Err(format!(
                "the metadata of all documents together is {metadata_bytes} bytes, over the limit of {max_metadata_bytes}"
            ));
        }
        let documents = self
            .documents
            .into_iter()
            .map(DocumentInput::read)
            .collect::<Result<_, _>>()
            .map_err(|error| format!("metadata: {error}"))?;
        Ok(ScanInput {
            generation: self.generation,
            documents,
        })
    }
}

impl TryFrom<UnreadScan> for ScanInput {
    type Error = String;

    fn try_from(scan: UnreadScan) -> Result<Self, Self::Error> {
        scan.read(MAX_METADATA_BYTES)
    }
}

impl DocumentInput<Box<RawValue>> {
    fn read(self) -> serde_json::Result<DocumentInput> {
        Ok(DocumentInput {
            metadata: serde_json::from_str(self.metadata.get())?,
            relative_path: self.relative_path,
            title: self.title,
            body: self.body,
            content_hash: self.content_hash,
            kind: self.kind,
            status: self.status,
        })
    }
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
        if sqlx::query_scalar::<_, bool>(
            "SELECT retired FROM state.knowledge_work WHERE source_uuid=$1",
        )
        .bind(source)
        .fetch_optional(&mut *tx)
        .await?
        .unwrap_or(false)
        {
            return Err(invalid("Knowledge source retired by declaration"));
        }
        if generation != input.generation {
            return Err(invalid("Scan generation conflict; rescan before retrying"));
        }
        let docs = serde_json::to_value(&input.documents)?;
        let changed = apply_documents(&mut tx, source, &docs).await?;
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
        sqlx::query(
            "UPDATE state.knowledge_work SET pending=pending+1,reason='external ingest',
            indexed_generation=NULL,expires_at=NULL,fence=fence+1,due_at=now()
            WHERE source_uuid=$1 AND NOT retired",
        )
        .bind(source)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(serde_json::json!({"generation": generation + 1,
            "documents": input.documents.len(), "revisions_written": changed}))
    }
}

pub(crate) async fn apply_documents(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    source: Uuid,
    docs: &Value,
) -> Result<u64, PersistError> {
    sqlx::query!(
        "INSERT INTO memory.knowledge_documents(source_uuid, relative_path)
             SELECT $1, x.relative_path FROM jsonb_to_recordset($2) AS x(relative_path text)
             ON CONFLICT(source_uuid, relative_path) DO UPDATE SET deleted_at = NULL
             WHERE memory.knowledge_documents.deleted_at IS NOT NULL",
        source,
        docs
    )
    .execute(&mut **tx)
    .await?;
    let changed = sqlx::query_file!(
        "src/store/persistence/project_knowledge/ingest.sql",
        source,
        docs
    )
    .execute(&mut **tx)
    .await?
    .rows_affected();
    Ok(changed)
}
pub(crate) async fn complete_scan(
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
