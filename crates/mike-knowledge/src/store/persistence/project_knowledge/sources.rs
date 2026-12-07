use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::documents::{MachineSourceInput, RegisteredSource, SourceInput, SourceOwner};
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
            .ok_or_else(|| invalid("Source name already refers to a different root"))?;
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
            owners: inputs.iter().map(|input| input.location_uuid).collect(),
            names: inputs.iter().map(|input| input.name.clone()).collect(),
            roots: inputs.iter().map(|input| input.root_path.clone()).collect(),
        };
        let mut tx = self.pool().begin().await?;
        mark_scope_writer(&mut tx).await?;
        let mut registered = upsert_location_sources(&mut tx, &all).await?;
        let moved = unmatched(&registered);
        if !moved.is_empty() {
            let retry = all.pick(&moved);
            reroot_location_sources(&mut tx, &retry).await?;
            let again = upsert_location_sources(&mut tx, &retry).await?;
            refill(&mut registered, &moved, again);
        }
        tx.commit().await?;
        Ok(registered)
    }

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
            owners: inputs.iter().map(|input| input.machine_uuid).collect(),
            names: inputs.iter().map(|input| input.name.clone()).collect(),
            roots: inputs.iter().map(|input| input.root_path.clone()).collect(),
        };
        let mut tx = self.pool().begin().await?;
        mark_scope_writer(&mut tx).await?;
        let mut registered = upsert_machine_sources(&mut tx, &all).await?;
        let moved = unmatched(&registered);
        if !moved.is_empty() {
            let retry = all.pick(&moved);
            reroot_machine_sources(&mut tx, &retry).await?;
            let again = upsert_machine_sources(&mut tx, &retry).await?;
            refill(&mut registered, &moved, again);
        }
        tx.commit().await?;
        Ok(registered)
    }
}

async fn reroot_location_sources(
    tx: &mut Tx<'_>,
    columns: &SourceColumns,
) -> Result<(), PersistError> {
    sqlx::query!(
        "UPDATE memory.knowledge_sources s
            SET root_path = x.root_path, root_kind = COALESCE(k.root_kind, 'absolute'),
                rel_root = k.rel_root, memory_base = k.memory_base
           FROM unnest($1::uuid[], $2::text[], $3::text[]) AS x(location_uuid, name, root_path)
          CROSS JOIN LATERAL memory.classify_knowledge_root(x.location_uuid, x.root_path) k
          WHERE s.location_uuid = x.location_uuid AND s.name = x.name
            AND s.root_path <> x.root_path",
        &columns.owners,
        &columns.names,
        &columns.roots
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn upsert_location_sources(
    tx: &mut Tx<'_>,
    columns: &SourceColumns,
) -> Result<Vec<Option<RegisteredSource>>, PersistError> {
    let rows = sqlx::query!(
        r#"WITH input AS (
               SELECT x.ord, x.location_uuid, x.name, x.root_path,
                      COALESCE(k.root_kind, 'absolute') AS root_kind, k.rel_root, k.memory_base
                 FROM unnest($1::uuid[], $2::text[], $3::text[])
                      WITH ORDINALITY AS x(location_uuid, name, root_path, ord)
                CROSS JOIN LATERAL memory.classify_knowledge_root(x.location_uuid, x.root_path) k
           ), inserted AS (
               INSERT INTO memory.knowledge_sources(location_uuid, name, root_path,
                                                    root_kind, rel_root, memory_base)
               SELECT location_uuid, name, root_path, root_kind, rel_root, memory_base
                 FROM input ORDER BY ord
               ON CONFLICT (location_uuid, name) DO SELECT
               RETURNING location_uuid, name, source_uuid, generation, root_path
           )
           SELECT i.ord AS "ord!", n.source_uuid AS "source_uuid!", n.generation AS "generation!"
             FROM input i
             JOIN inserted n ON n.location_uuid = i.location_uuid AND n.name = i.name
                            AND n.root_path = i.root_path"#,
        &columns.owners,
        &columns.names,
        &columns.roots
    )
    .fetch_all(&mut **tx)
    .await?;
    slots(
        columns.names.len(),
        rows.into_iter()
            .map(|row| (row.ord, row.source_uuid, row.generation)),
    )
}

async fn reroot_machine_sources(
    tx: &mut Tx<'_>,
    columns: &SourceColumns,
) -> Result<(), PersistError> {
    sqlx::query!(
        "UPDATE memory.knowledge_sources s
            SET root_path = x.root_path, root_kind = 'absolute', rel_root = NULL,
                memory_base = NULL
           FROM unnest($1::uuid[], $2::text[], $3::text[]) AS x(machine_uuid, name, root_path)
          WHERE s.machine_uuid = x.machine_uuid AND s.name = x.name
            AND s.root_path <> x.root_path",
        &columns.owners,
        &columns.names,
        &columns.roots
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn upsert_machine_sources(
    tx: &mut Tx<'_>,
    columns: &SourceColumns,
) -> Result<Vec<Option<RegisteredSource>>, PersistError> {
    let rows = sqlx::query!(
        r#"WITH input AS (
               SELECT x.ord, x.machine_uuid, x.name, x.root_path
                 FROM unnest($1::uuid[], $2::text[], $3::text[])
                      WITH ORDINALITY AS x(machine_uuid, name, root_path, ord)
           ), adopted AS (
               UPDATE memory.knowledge_sources s
                  SET machine_uuid = i.machine_uuid, root_kind = 'absolute', rel_root = NULL,
                      memory_base = NULL
                 FROM input i
                WHERE s.machine_uuid IS NULL AND s.location_uuid IS NULL
                  AND s.name = i.name AND s.root_path = i.root_path
                  AND NOT EXISTS (SELECT 1 FROM memory.knowledge_sources o
                                   WHERE o.machine_uuid = i.machine_uuid AND o.name = i.name)
               RETURNING s.machine_uuid, s.name, s.source_uuid, s.generation, s.root_path
           ), inserted AS (
               INSERT INTO memory.knowledge_sources(machine_uuid, name, root_path, root_kind)
               SELECT i.machine_uuid, i.name, i.root_path, 'absolute' FROM input i
                WHERE NOT EXISTS (SELECT 1 FROM adopted a
                                   WHERE a.machine_uuid = i.machine_uuid AND a.name = i.name)
                ORDER BY i.ord
               ON CONFLICT (machine_uuid, name) WHERE machine_uuid IS NOT NULL DO SELECT
               RETURNING machine_uuid, name, source_uuid, generation, root_path
           ), registered AS (
               SELECT * FROM adopted UNION ALL SELECT * FROM inserted
           )
           SELECT i.ord AS "ord!", n.source_uuid AS "source_uuid!", n.generation AS "generation!"
             FROM input i
             JOIN registered n ON n.machine_uuid = i.machine_uuid AND n.name = i.name
                            AND n.root_path = i.root_path"#,
        &columns.owners,
        &columns.names,
        &columns.roots
    )
    .fetch_all(&mut **tx)
    .await?;
    slots(
        columns.names.len(),
        rows.into_iter()
            .map(|row| (row.ord, row.source_uuid, row.generation)),
    )
}

struct SourceColumns {
    owners: Vec<Uuid>,
    names: Vec<String>,
    roots: Vec<String>,
}

impl SourceColumns {
    fn pick(&self, indexes: &[usize]) -> SourceColumns {
        SourceColumns {
            owners: indexes.iter().map(|&i| self.owners[i]).collect(),
            names: indexes.iter().map(|&i| self.names[i].clone()).collect(),
            roots: indexes.iter().map(|&i| self.roots[i].clone()).collect(),
        }
    }
}

fn unmatched(registered: &[Option<RegisteredSource>]) -> Vec<usize> {
    registered
        .iter()
        .enumerate()
        .filter(|(_, slot)| slot.is_none())
        .map(|(index, _)| index)
        .collect()
}

fn refill(
    registered: &mut [Option<RegisteredSource>],
    indexes: &[usize],
    again: Vec<Option<RegisteredSource>>,
) {
    for (&index, slot) in indexes.iter().zip(again) {
        registered[index] = slot;
    }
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
