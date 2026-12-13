use super::{Seen, automatic_moves, vanished_main};
use crate::store::persistence::location_instructions::{LocationInstructions, write_instructions};
use crate::store::persistence::location_lifecycle::{CheckoutRow, write_marks};
use crate::store::persistence::location_move::move_in;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::workspace::git_repo::off_request_threads;
use crate::workspace::instruction_files::{Cache, cached_files};
use std::path::Path;
use uuid::Uuid;

pub struct Facts {
    row: CheckoutRow,
    seen: Seen,
    read: Option<LocationInstructions>,
    move_to: Option<String>,
    pub cache: Cache,
    pub bytes: i64,
}

pub async fn inspect(
    db: &PersistHandle,
    machine: Uuid,
    location: Uuid,
    cache: Cache,
    dirty: Vec<String>,
) -> Result<Facts, PersistError> {
    let row=sqlx::query_as::<_,CheckoutRow>("SELECT l.location_uuid,l.root_path,l.project_id,p.project_uuid,
        l.origin_url,l.parent_location_uuid,l.present_at,l.created_at FROM projects.locations l
        JOIN projects.projects p ON p.id=l.project_id WHERE l.machine_uuid=$1 AND l.location_uuid=$2")
        .bind(machine).bind(location).fetch_one(db.pool()).await?;
    let mut facts = off_request_threads("checkout facts", move || observe(row, cache, dirty))
        .await
        .ok_or_else(|| PersistError::DataInvariant("checkout observation timed out".into()))??;
    if vanished_main(&facts.row, &facts.seen) {
        facts.move_to = candidate(db, machine, &facts.row).await?;
    }
    Ok(facts)
}

fn observe(row: CheckoutRow, mut cache: Cache, dirty: Vec<String>) -> Result<Facts, PersistError> {
    let root = Path::new(&row.root_path);
    if let Err(error) = std::fs::metadata(root)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(PersistError::DataInvariant(error.to_string()));
    }
    let seen = Seen::of(&row);
    let mut bytes = 0;
    let read = if seen.present {
        let files = cached_files(root, &mut cache, &dirty, &mut bytes)?;
        Some(LocationInstructions {
            location_uuid: row.location_uuid,
            default_branch: seen
                .identity
                .as_ref()
                .and_then(|i| i.default_branch.clone()),
            files,
        })
    } else {
        None
    };
    Ok(Facts {
        row,
        seen,
        read,
        move_to: None,
        cache,
        bytes,
    })
}

async fn candidate(
    db: &PersistHandle,
    machine: Uuid,
    row: &CheckoutRow,
) -> Result<Option<String>, PersistError> {
    let rows = sqlx::query_as::<_, CheckoutRow>(
        "SELECT l.location_uuid,l.root_path,l.project_id,p.project_uuid,
        l.origin_url,l.parent_location_uuid,l.present_at,l.created_at FROM projects.locations l
        JOIN projects.projects p ON p.id=l.project_id WHERE l.machine_uuid=$1
        AND (l.project_id=$2 OR starts_with($3,rtrim(l.root_path,'/')||'/')) LIMIT 65",
    )
    .bind(machine)
    .bind(row.project_id)
    .bind(&row.root_path)
    .fetch_all(db.pool())
    .await?;
    if rows.len() > 64 {
        tracing::warn!(location=%row.location_uuid,"checkout move candidate budget exceeded");
        return Ok(None);
    }
    let seen = super::look(&rows)
        .await
        .ok_or_else(|| PersistError::DataInvariant("move lookup timed out".into()))?;
    Ok(automatic_moves(&rows, &seen)
        .into_iter()
        .find(|(id, _)| *id == row.location_uuid)
        .map(|(_, to)| to))
}

impl Facts {
    pub async fn write(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        machine: Uuid,
    ) -> Result<bool, PersistError> {
        let location = self.row.location_uuid;
        let marks = super::marks(
            std::slice::from_ref(&self.row),
            std::slice::from_ref(&self.seen),
        );
        let mut changed = false;
        if let Some(origin) = self
            .seen
            .identity
            .as_ref()
            .and_then(|i| i.origin_url.as_deref())
        {
            changed = sqlx::query(
                "UPDATE projects.locations SET origin_url=$2 WHERE location_uuid=$1
                  AND origin_url IS DISTINCT FROM $2 AND machine_uuid=$3",
            )
            .bind(location)
            .bind(origin)
            .bind(machine)
            .execute(&mut **tx)
            .await?
            .rows_affected()
                > 0;
        }
        write_marks(tx, machine, &marks).await?;
        if let Some(read) = &self.read {
            write_instructions(tx, machine, std::slice::from_ref(read)).await?;
        }
        if let Some(to) = &self.move_to {
            move_in(tx, location, to).await?;
            changed = true;
        }
        Ok(changed)
    }
}
