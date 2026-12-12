use super::{Claim, Cost, Tx};
use crate::knowledge_scan::sync::Spec;
use crate::store::persistence::project_knowledge::sources::{
    SourceColumns, upsert_location_sources, upsert_machine_sources,
};
use crate::store::persistence::{PersistError, PersistHandle, project_state::mark_scope_writer};
use uuid::Uuid;

impl Claim {
    pub(crate) async fn publish_catalog(
        &self,
        db: &PersistHandle,
        specs: &[Spec],
        error: Option<&str>,
    ) -> Result<(), PersistError> {
        let mut tx = db.pool().begin().await?;
        self.lock(&mut tx).await?;
        mark_scope_writer(&mut tx).await?;
        let columns = SourceColumns {
            owners: vec![self.location_uuid.unwrap_or(self.machine_uuid); specs.len()],
            names: specs.iter().map(|s| s.name.clone()).collect(),
            roots: specs
                .iter()
                .map(|s| s.root.to_string_lossy().into_owned())
                .collect(),
        };
        let rows = if self.location_uuid.is_some() {
            upsert_location_sources(&mut tx, &columns).await?
        } else {
            upsert_machine_sources(&mut tx, &columns).await?
        };
        let ids = rows
            .into_iter()
            .map(|r| {
                r.map(|s| s.source_uuid).ok_or_else(|| {
                    PersistError::DataInvariant("missing source registration".into())
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let specs = specs
            .iter()
            .map(|s| serde_json::json!({"name":s.name,"kind":s.kind,"scope":s.scope,"declared":s.declared}))
            .collect::<Vec<_>>();
        sqlx::query("INSERT INTO state.knowledge_work AS w(machine_uuid,location_uuid,source_uuid,purpose,specification)
            SELECT $1,$2,x.id,'collect',x.spec FROM unnest($3::uuid[],$4::jsonb[]) AS x(id,spec)
            ON CONFLICT(source_uuid) DO UPDATE SET specification=excluded.specification,
             retired=false, pending=w.pending+1, spec_version=w.spec_version+1,
             fence=w.fence+1, expires_at=NULL, indexed_generation=NULL, attempts=0, due_at=now(), reason='specification'
            WHERE w.retired OR w.specification IS DISTINCT FROM excluded.specification")
            .bind(self.machine_uuid).bind(self.location_uuid).bind(&ids).bind(&specs).execute(&mut *tx).await?;
        if let Some(reason) = error {
            self.retry(&mut tx, reason).await?;
        } else {
            let changed = if let Some(location) = self.location_uuid {
                retire(&mut tx, location, &ids).await?
            } else {
                false
            };
            self.finish(
                &mut tx,
                Cost {
                    changed,
                    ..Cost::default()
                },
            )
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

async fn retire(tx: &mut Tx<'_>, location: Uuid, ids: &[Uuid]) -> Result<bool, PersistError> {
    let result=sqlx::query("WITH removed AS (
        UPDATE state.knowledge_work SET retired=true,fence=fence+1,expires_at=NULL,processed=pending,
            reason='removed',indexed_generation=NULL
          WHERE location_uuid=$1 AND specification->>'declared'='true' AND NOT retired
            AND NOT(source_uuid=ANY($2)) RETURNING source_uuid
        ), advanced AS (
        UPDATE memory.knowledge_sources s SET generation=generation+1,scan_fingerprint=NULL,
            scan_fingerprint_generation=NULL FROM removed r WHERE s.source_uuid=r.source_uuid
            RETURNING s.source_uuid
        ) UPDATE memory.knowledge_documents d SET deleted_at=now() FROM advanced a
          WHERE d.source_uuid=a.source_uuid AND d.deleted_at IS NULL")
        .bind(location).bind(ids).execute(&mut **tx).await?;
    Ok(result.rows_affected() > 0)
}
