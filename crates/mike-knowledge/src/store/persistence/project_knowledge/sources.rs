use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

#[cfg(test)]
use super::documents::{MachineSourceInput, SourceOwner};
use super::documents::{RegisteredSource, SourceInput};
use super::invalid;
use crate::store::persistence::PersistError;
use crate::store::persistence::project_state::mark_scope_writer;

type Tx<'t> = Transaction<'t, Postgres>;

impl crate::store::persistence::knowledge_repo::KnowledgeDb<'_> {
    pub async fn register_knowledge_source(
        self,
        input: &SourceInput,
    ) -> Result<Value, PersistError> {
        let registered = self
            .register_knowledge_sources(std::slice::from_ref(input))
            .await?
            .pop()
            .flatten()
            .ok_or_else(|| invalid("Source name belongs to a different collector"))?;
        Ok(json!({"source_uuid": registered.source_uuid, "generation": registered.generation}))
    }

    pub async fn register_knowledge_sources(
        self,
        inputs: &[SourceInput],
    ) -> Result<Vec<Option<RegisteredSource>>, PersistError> {
        if inputs
            .iter()
            .any(|input| input.name.trim().is_empty() || input.root_path.trim().is_empty())
        {
            return Err(invalid("Source name and root path must not be empty"));
        }
        let all = SourceColumns {
            collectors: vec!["external".into(); inputs.len()],
            owners: inputs.iter().map(|input| input.location_uuid).collect(),
            names: inputs.iter().map(|input| input.name.clone()).collect(),
            roots: inputs.iter().map(|input| input.root_path.clone()).collect(),
        };
        let mut tx = self.pool().begin().await?;
        mark_scope_writer(&mut tx).await?;
        let registered = upsert_location_sources(&mut tx, &all).await?;
        tx.commit().await?;
        Ok(registered)
    }
}

#[cfg(test)]
impl crate::store::persistence::knowledge_repo::KnowledgeDb<'_> {
    pub async fn stored_source_root(
        self,
        owner: SourceOwner,
        name: &str,
    ) -> Result<Option<String>, PersistError> {
        let sql = match owner {
            SourceOwner::Location(_) => {
                "SELECT r.effective_root FROM memory.knowledge_sources s
                   JOIN memory.knowledge_source_roots r ON r.source_uuid = s.source_uuid
                  WHERE s.location_uuid = $1 AND s.name = $2"
            }
            SourceOwner::Machine(_) => {
                "SELECT r.effective_root FROM memory.knowledge_sources s
                   JOIN memory.knowledge_source_roots r ON r.source_uuid = s.source_uuid
                  WHERE s.machine_uuid = $1 AND s.name = $2"
            }
        };
        Ok(sqlx::query_scalar::<_, Option<String>>(sql)
            .bind(owner.uuid())
            .bind(name)
            .fetch_optional(self.pool())
            .await?
            .flatten())
    }

    pub async fn register_machine_knowledge_sources(
        self,
        inputs: &[MachineSourceInput],
    ) -> Result<Vec<Option<RegisteredSource>>, PersistError> {
        if inputs
            .iter()
            .any(|input| input.name.trim().is_empty() || input.root_path.trim().is_empty())
        {
            return Err(invalid("Source name and root path must not be empty"));
        }
        let all = SourceColumns {
            collectors: vec!["external".into(); inputs.len()],
            owners: inputs.iter().map(|input| input.machine_uuid).collect(),
            names: inputs.iter().map(|input| input.name.clone()).collect(),
            roots: inputs.iter().map(|input| input.root_path.clone()).collect(),
        };
        let mut tx = self.pool().begin().await?;
        mark_scope_writer(&mut tx).await?;
        let registered = upsert_machine_sources(&mut tx, &all).await?;
        tx.commit().await?;
        Ok(registered)
    }
}

pub(crate) async fn upsert_location_sources(
    tx: &mut Tx<'_>,
    columns: &SourceColumns,
) -> Result<Vec<Option<RegisteredSource>>, PersistError> {
    let rows = sqlx::query!(
        r#"WITH input AS (
               SELECT x.ord, x.location_uuid, x.name, x.collector,
                      COALESCE(k.root_kind, 'absolute') AS root_kind, k.rel_root, k.memory_base,
                      CASE WHEN COALESCE(k.root_kind, 'absolute') = 'absolute'
                           THEN x.root_path END AS root_path
                 FROM unnest($1::uuid[], $2::text[], $3::text[], $4::text[])
                      WITH ORDINALITY AS x(location_uuid, name, root_path, collector, ord)
                CROSS JOIN LATERAL memory.classify_knowledge_root(x.location_uuid, x.root_path) k
           ), upserted AS (
               INSERT INTO memory.knowledge_sources AS s(location_uuid, name, root_path,
                                                         root_kind, rel_root, memory_base, collector)
               SELECT location_uuid, name, root_path, root_kind, rel_root, memory_base, collector
                 FROM input ORDER BY ord
               ON CONFLICT (location_uuid, name) DO UPDATE
                  SET root_kind = EXCLUDED.root_kind, rel_root = EXCLUDED.rel_root,
                      memory_base = EXCLUDED.memory_base, root_path = EXCLUDED.root_path
                WHERE s.collector = EXCLUDED.collector
                  AND (s.root_kind IS DISTINCT FROM EXCLUDED.root_kind
                   OR s.rel_root IS DISTINCT FROM EXCLUDED.rel_root
                   OR s.memory_base IS DISTINCT FROM EXCLUDED.memory_base
                   OR s.root_path IS DISTINCT FROM EXCLUDED.root_path)
               RETURNING location_uuid, name, source_uuid, generation
           )
           SELECT i.ord AS "ord!", COALESCE(n.source_uuid, s.source_uuid) AS "source_uuid!",
                  COALESCE(n.generation, s.generation) AS "generation!"
             FROM input i
             LEFT JOIN upserted n ON n.location_uuid = i.location_uuid AND n.name = i.name
             LEFT JOIN memory.knowledge_sources s
                    ON s.location_uuid = i.location_uuid AND s.name = i.name AND s.collector = i.collector
            WHERE n.source_uuid IS NOT NULL OR s.source_uuid IS NOT NULL"#,
        &columns.owners,
        &columns.names,
        &columns.roots,
        &columns.collectors
    )
    .fetch_all(&mut **tx)
    .await?;
    slots(
        columns.names.len(),
        rows.into_iter()
            .map(|row| (row.ord, row.source_uuid, row.generation)),
    )
}

pub(crate) async fn upsert_machine_sources(
    tx: &mut Tx<'_>,
    columns: &SourceColumns,
) -> Result<Vec<Option<RegisteredSource>>, PersistError> {
    let rows = sqlx::query!(
        r#"WITH input AS (
               SELECT x.ord, x.machine_uuid, x.name, x.root_path, x.collector
                 FROM unnest($1::uuid[], $2::text[], $3::text[], $4::text[])
                      WITH ORDINALITY AS x(machine_uuid, name, root_path, collector, ord)
           ), adopted AS (
               UPDATE memory.knowledge_sources s
                  SET machine_uuid = i.machine_uuid, root_kind = 'absolute', rel_root = NULL,
                      memory_base = NULL
                 FROM input i
                WHERE s.machine_uuid IS NULL AND s.location_uuid IS NULL
                  AND s.name = i.name AND s.root_path = i.root_path AND s.collector = i.collector
                  AND NOT EXISTS (SELECT 1 FROM memory.knowledge_sources o
                                   WHERE o.machine_uuid = i.machine_uuid AND o.name = i.name)
               RETURNING s.machine_uuid, s.name, s.source_uuid, s.generation
           ), upserted AS (
               INSERT INTO memory.knowledge_sources AS s(machine_uuid, name, root_path, root_kind, collector)
               SELECT i.machine_uuid, i.name, i.root_path, 'absolute', i.collector FROM input i
                WHERE NOT EXISTS (SELECT 1 FROM adopted a
                                   WHERE a.machine_uuid = i.machine_uuid AND a.name = i.name)
                ORDER BY i.ord
               ON CONFLICT (machine_uuid, name) WHERE machine_uuid IS NOT NULL DO UPDATE
                  SET root_path = EXCLUDED.root_path, root_kind = 'absolute', rel_root = NULL,
                      memory_base = NULL
                WHERE s.collector = EXCLUDED.collector
                  AND (s.root_path IS DISTINCT FROM EXCLUDED.root_path
                   OR s.root_kind IS DISTINCT FROM 'absolute'
                   OR s.rel_root IS NOT NULL OR s.memory_base IS NOT NULL)
               RETURNING machine_uuid, name, source_uuid, generation
           ), registered AS (
               SELECT * FROM adopted UNION ALL SELECT * FROM upserted
           )
           SELECT i.ord AS "ord!", COALESCE(n.source_uuid, s.source_uuid) AS "source_uuid!",
                  COALESCE(n.generation, s.generation) AS "generation!"
             FROM input i
             LEFT JOIN registered n ON n.machine_uuid = i.machine_uuid AND n.name = i.name
             LEFT JOIN memory.knowledge_sources s
                    ON s.machine_uuid = i.machine_uuid AND s.name = i.name AND s.collector = i.collector
            WHERE n.source_uuid IS NOT NULL OR s.source_uuid IS NOT NULL"#,
        &columns.owners,
        &columns.names,
        &columns.roots,
        &columns.collectors
    )
    .fetch_all(&mut **tx)
    .await?;
    slots(
        columns.names.len(),
        rows.into_iter()
            .map(|row| (row.ord, row.source_uuid, row.generation)),
    )
}

pub(crate) struct SourceColumns {
    pub(crate) owners: Vec<Uuid>,
    pub(crate) collectors: Vec<String>,
    pub(crate) names: Vec<String>,
    pub(crate) roots: Vec<String>,
}

fn slots(
    len: usize,
    rows: impl Iterator<Item = (i64, Uuid, i64)>,
) -> Result<Vec<Option<RegisteredSource>>, PersistError> {
    let mut registered: Vec<Option<RegisteredSource>> =
        std::iter::repeat_with(|| None).take(len).collect();
    for (ord, source_uuid, generation) in rows {
        let slot = usize::try_from(ord - 1)
            .ok()
            .and_then(|index| registered.get_mut(index))
            .ok_or_else(|| invalid("Source registration answered an unknown position"))?;
        *slot = Some(RegisteredSource {
            source_uuid,
            generation,
        });
    }
    Ok(registered)
}
