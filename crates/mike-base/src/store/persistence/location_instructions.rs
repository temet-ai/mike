use uuid::Uuid;

use super::PersistError;
use crate::workspace::instruction_files::InstructionFile;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationInstructions {
    pub location_uuid: Uuid,
    pub default_branch: Option<String>,
    pub files: Vec<InstructionFile>,
}

#[derive(Debug, Default)]
struct Columns {
    locations: Vec<Uuid>,
    branches: Vec<Option<String>>,
    file_locations: Vec<Uuid>,
    rel_paths: Vec<String>,
    kinds: Vec<String>,
    hashes: Vec<String>,
    sizes: Vec<i64>,
}

impl Columns {
    fn of(read: &[LocationInstructions]) -> Self {
        let mut columns = Self::default();
        for location in read {
            columns.locations.push(location.location_uuid);
            columns.branches.push(location.default_branch.clone());
            for file in &location.files {
                columns.file_locations.push(location.location_uuid);
                columns.rel_paths.push(file.rel_path.clone());
                columns.kinds.push(file.kind.as_db_str().to_owned());
                columns.hashes.push(file.sha256.clone());
                columns.sizes.push(file.bytes);
            }
        }
        columns
    }
}

type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;

#[cfg(any(test, feature = "test-seams"))]
impl super::PersistHandle {
    pub async fn record_location_instructions(
        &self,
        machine: Uuid,
        read: &[LocationInstructions],
    ) -> Result<(), PersistError> {
        if read.is_empty() {
            return Ok(());
        }
        let mut tx = self.pool().begin().await?;
        write_instructions(&mut tx, machine, read).await?;
        tx.commit().await?;
        Ok(())
    }
}

async fn write_branches(
    tx: &mut Tx<'_>,
    machine: Uuid,
    columns: &Columns,
) -> Result<(), PersistError> {
    sqlx::query!(
        "UPDATE projects.locations l SET default_branch = m.branch
           FROM unnest($2::uuid[], $3::text[]) AS m(location_uuid, branch)
          WHERE l.machine_uuid = $1 AND l.location_uuid = m.location_uuid
            AND l.default_branch IS DISTINCT FROM m.branch",
        machine,
        &columns.locations[..],
        &columns.branches[..] as &[Option<String>],
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn delete_gone_files(
    tx: &mut Tx<'_>,
    machine: Uuid,
    columns: &Columns,
) -> Result<(), PersistError> {
    sqlx::query!(
        "DELETE FROM projects.location_instruction_files s
          USING projects.locations l
          WHERE l.machine_uuid = $1 AND l.location_uuid = ANY($2::uuid[])
            AND s.location_uuid = l.location_uuid
            AND NOT EXISTS (
                SELECT 1 FROM unnest($3::uuid[], $4::text[]) AS f(location_uuid, rel_path)
                 WHERE f.location_uuid = s.location_uuid AND f.rel_path = s.rel_path)",
        machine,
        &columns.locations[..],
        &columns.file_locations[..],
        &columns.rel_paths[..],
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn upsert_files(
    tx: &mut Tx<'_>,
    machine: Uuid,
    columns: &Columns,
) -> Result<(), PersistError> {
    sqlx::query!(
        "INSERT INTO projects.location_instruction_files
                (location_uuid, rel_path, kind, sha256, bytes)
         SELECT f.location_uuid, f.rel_path, f.kind, f.sha256, f.bytes
           FROM unnest($2::uuid[], $3::text[], $4::text[], $5::text[], $6::int8[])
                AS f(location_uuid, rel_path, kind, sha256, bytes)
           JOIN projects.locations l
             ON l.location_uuid = f.location_uuid AND l.machine_uuid = $1
         ON CONFLICT (location_uuid, rel_path) DO UPDATE
            SET kind = EXCLUDED.kind, sha256 = EXCLUDED.sha256,
                bytes = EXCLUDED.bytes, seen_at = now()
          WHERE (location_instruction_files.kind, location_instruction_files.sha256,
                 location_instruction_files.bytes)
                IS DISTINCT FROM (EXCLUDED.kind, EXCLUDED.sha256, EXCLUDED.bytes)",
        machine,
        &columns.file_locations[..],
        &columns.rel_paths[..],
        &columns.kinds[..],
        &columns.hashes[..],
        &columns.sizes[..],
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn write_instructions(
    tx: &mut Tx<'_>,
    machine: Uuid,
    read: &[LocationInstructions],
) -> Result<(), PersistError> {
    let columns = Columns::of(read);
    write_branches(tx, machine, &columns).await?;
    delete_gone_files(tx, machine, &columns).await?;
    upsert_files(tx, machine, &columns).await?;
    Ok(())
}
