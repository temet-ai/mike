use super::{Claim, Cost};
use crate::knowledge_scan::delta::{Delta, Manifest};
use crate::store::persistence::project_knowledge::documents::{apply_documents, complete_scan};
use crate::store::persistence::{PersistError, PersistHandle};
use uuid::Uuid;

impl Claim {
    pub async fn manifest(&self, db: &PersistHandle) -> Result<Manifest, PersistError> {
        if self.indexed_generation != self.generation || self.generation.is_none() {
            return Ok(Manifest::default());
        }
        let saved = sqlx::query_scalar::<_, serde_json::Value>(
            "SELECT files FROM memory.knowledge_file_state WHERE source_uuid=$1",
        )
        .bind(self.source_uuid)
        .fetch_optional(db.pool())
        .await?;
        Ok(saved
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default())
    }

    pub async fn publish(
        &self,
        db: &PersistHandle,
        source: Uuid,
        delta: Delta,
    ) -> Result<Cost, PersistError> {
        let print = delta.fingerprint();
        let changed = self.scan_fingerprint_generation != self.generation
            || self.scan_fingerprint.as_ref() != Some(&print);
        let generation = self
            .generation
            .ok_or_else(|| PersistError::DataInvariant("unowned source".into()))?;
        let recovered = self.last_failure_generation == Some(generation);
        let next = generation + i64::from(changed || recovered);
        let cost = Cost {
            generation: Some(next),
            bytes: delta.bytes,
            unchanged: delta.unchanged,
            files: delta.files.len() as i64,
            changed,
        };
        let files = serde_json::to_value(&delta.files)?;
        let mut tx = db.pool().begin().await?;
        self.lock(&mut tx).await?;
        if changed {
            let docs = serde_json::to_value(&delta.changed)?;
            apply_documents(&mut tx, source, &docs).await?;
            sqlx::query(
                "UPDATE memory.knowledge_documents SET deleted_at=now()
              WHERE source_uuid=$1 AND deleted_at IS NULL AND NOT (relative_path=ANY($2))",
            )
            .bind(source)
            .bind(delta.current())
            .execute(&mut *tx)
            .await?;
        }
        if changed || recovered {
            complete_scan(&mut tx, source).await?;
        }
        sqlx::query("INSERT INTO memory.knowledge_file_state AS f(source_uuid,files) VALUES ($1,$2)
            ON CONFLICT(source_uuid) DO UPDATE SET files=excluded.files WHERE f.files IS DISTINCT FROM excluded.files")
            .bind(source).bind(files).execute(&mut *tx).await?;
        sqlx::query(
            "UPDATE memory.knowledge_sources SET scan_fingerprint=$2,
            scan_fingerprint_generation=generation,last_heartbeat_at=now()
            WHERE source_uuid=$1 AND (scan_fingerprint_generation IS DISTINCT FROM generation
                OR last_heartbeat_at IS NULL OR last_heartbeat_at<now()-interval '30 minutes')",
        )
        .bind(source)
        .bind(&print)
        .execute(&mut *tx)
        .await?;
        self.finish(&mut tx, cost).await?;
        tx.commit().await?;
        Ok(cost)
    }
}
