use super::{Claim, Cost, Tx};
use crate::knowledge_scan::sync::Spec;
use crate::store::persistence::project_knowledge::SourceOwner;
use crate::store::persistence::project_knowledge::sources::{
    SourceColumns, upsert_location_sources, upsert_machine_sources,
};
use crate::store::persistence::{PersistError, PersistHandle, project_state::mark_scope_writer};
use uuid::Uuid;

impl Claim {
    pub(crate) async fn wait_for_checkout(&self, db: &PersistHandle) -> Result<bool, PersistError> {
        let mut tx = db.pool().begin().await?;
        self.lock(&mut tx).await?;
        let parked = sqlx::query(
            "UPDATE state.knowledge_work w SET expires_at=NULL, attempts=0, last_error=NULL,
                    reason='checkout_absent', due_at='infinity'
               FROM projects.locations l
              WHERE w.id=$1 AND w.fence=$2 AND w.pending=$3 AND w.purpose='catalog'
                AND w.expires_at>clock_timestamp()
                AND l.location_uuid=w.location_uuid AND l.gone_at IS NOT NULL",
        )
        .bind(self.id)
        .bind(self.fence)
        .bind(self.pending)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        tx.commit().await?;
        Ok(parked)
    }

    pub(crate) async fn publish_catalog(
        &self,
        db: &PersistHandle,
        specs: &[(Spec, bool)],
        error: Option<&str>,
    ) -> Result<bool, PersistError> {
        let mut tx = db.pool().begin().await?;
        self.lock(&mut tx).await?;
        mark_scope_writer(&mut tx).await?;
        let (ids, conflicts) = self.register(&mut tx, specs).await?;
        let conflict = self.conflict(&mut tx, &conflicts).await?;
        let failure = error.or(conflict.as_deref());
        let changed = match (self.location_uuid, error) {
            (Some(location), None) => retire(&mut tx, location, &ids).await?,
            _ => false,
        };
        if let Some(reason) = failure {
            self.retry(&mut tx, reason).await?;
        } else {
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
        Ok(failure.is_some())
    }

    async fn register(
        &self,
        tx: &mut Tx<'_>,
        specs: &[(Spec, bool)],
    ) -> Result<(Vec<Uuid>, Vec<String>), PersistError> {
        let columns = SourceColumns {
            collectors: specs
                .iter()
                .map(|(s, _)| if s.declared { "declaration" } else { "builtin" }.to_owned())
                .collect(),
            owners: vec![self.location_uuid.unwrap_or(self.machine_uuid); specs.len()],
            names: specs.iter().map(|(s, _)| s.name.clone()).collect(),
            roots: specs
                .iter()
                .map(|(s, _)| s.root.to_string_lossy().into_owned())
                .collect(),
        };
        let rows = if self.location_uuid.is_some() {
            upsert_location_sources(tx, &columns).await?
        } else {
            upsert_machine_sources(tx, &columns).await?
        };
        let mut ids = Vec::new();
        let mut selected = Vec::new();
        let mut conflicts = Vec::new();
        let mut present = Vec::new();
        for ((spec, exists), row) in specs.iter().zip(rows) {
            if let Some(source) = row {
                ids.push(source.source_uuid);
                if *exists {
                    present.push(source.source_uuid);
                }
                selected.push(serde_json::json!({"name":spec.name,"kind":spec.kind,"scope":spec.scope,"declared":spec.declared}));
            } else {
                conflicts.push(spec.name.clone());
            }
        }
        sqlx::query("INSERT INTO state.knowledge_work AS w(machine_uuid,location_uuid,source_uuid,purpose,specification)
            SELECT $1,$2,x.id,'collect',x.spec FROM unnest($3::uuid[],$4::jsonb[]) AS x(id,spec)
            ON CONFLICT(source_uuid) DO UPDATE SET specification=excluded.specification,
             retired=false, pending=w.pending+1, spec_version=w.spec_version+1,
             fence=w.fence+1, expires_at=NULL, indexed_generation=NULL, attempts=0, due_at=now(), reason='specification'
            WHERE w.retired OR w.specification IS DISTINCT FROM excluded.specification")
            .bind(self.machine_uuid).bind(self.location_uuid).bind(&ids).bind(&selected).execute(&mut **tx).await?;
        wake_returned(tx, &present).await?;
        Ok((ids, conflicts))
    }

    async fn conflict(
        &self,
        tx: &mut Tx<'_>,
        names: &[String],
    ) -> Result<Option<String>, PersistError> {
        if names.is_empty() {
            return Ok(None);
        }
        let owner = self.location_uuid.map_or(
            SourceOwner::Machine(self.machine_uuid),
            SourceOwner::Location,
        );
        let rows = sqlx::query_scalar::<_, String>(
            "SELECT format('%s owns %s at %s',s.collector,s.name,r.effective_root)
             FROM memory.knowledge_sources s
             JOIN memory.knowledge_source_roots r USING(source_uuid)
             WHERE s.name=ANY($3) AND (s.location_uuid=$1 OR ($1 IS NULL AND s.machine_uuid=$2))
             ORDER BY s.name",
        )
        .bind(self.location_uuid)
        .bind(self.machine_uuid)
        .bind(names)
        .fetch_all(&mut **tx)
        .await?;
        Ok(Some(format!(
            "source registration conflict for {owner}: {}",
            rows.join(", ")
        )))
    }
}

async fn wake_returned(tx: &mut Tx<'_>, present: &[Uuid]) -> Result<(), PersistError> {
    sqlx::query(
        "UPDATE state.knowledge_work SET due_at=now(), reason='root_returned'
          WHERE source_uuid=ANY($1) AND purpose='collect' AND due_at='infinity' AND NOT retired",
    )
    .bind(present)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn retire(tx: &mut Tx<'_>, location: Uuid, ids: &[Uuid]) -> Result<bool, PersistError> {
    let result=sqlx::query("WITH removed AS (
        UPDATE state.knowledge_work SET retired=true,fence=fence+1,expires_at=NULL,processed=pending,
            reason='removed',indexed_generation=NULL
          WHERE location_uuid=$1 AND specification->>'declared'='true' AND NOT retired
            AND NOT(source_uuid=ANY($2))
            AND source_uuid IN (SELECT s.source_uuid FROM memory.knowledge_sources s
                 WHERE s.location_uuid=$1 AND s.collector='declaration') RETURNING source_uuid
        ), advanced AS (
        UPDATE memory.knowledge_sources s SET generation=generation+1,scan_fingerprint=NULL,
            scan_fingerprint_generation=NULL FROM removed r WHERE s.source_uuid=r.source_uuid
            RETURNING s.source_uuid
        ) UPDATE memory.knowledge_documents d SET deleted_at=now() FROM advanced a
          WHERE d.source_uuid=a.source_uuid AND d.deleted_at IS NULL")
        .bind(location).bind(ids).execute(&mut **tx).await?;
    Ok(result.rows_affected() > 0)
}
