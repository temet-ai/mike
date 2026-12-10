use uuid::Uuid;

use super::seed_project_once;
use crate::store::persistence::PersistHandle;

pub async fn seed_fleet_folder(
    handle: &PersistHandle,
    folder: &str,
) -> anyhow::Result<(i64, Uuid)> {
    let machine = handle
        .host_machine()
        .ok_or_else(|| anyhow::anyhow!("the test handle has no host machine for {folder}"))?;
    let root = folder.trim_end_matches('/');
    let project = seed_project_once(handle.pool(), root).await?;
    let location: Uuid = sqlx::query_scalar(
        "INSERT INTO projects.locations (project_id, machine_uuid, root_path, replacement_done_at)
         VALUES ($1, $2, $3, now())
         ON CONFLICT (machine_uuid, root_path) DO UPDATE SET gone_at = NULL
         RETURNING location_uuid",
    )
    .bind(project)
    .bind(machine)
    .bind(root)
    .fetch_one(handle.pool())
    .await?;
    Ok((project, location))
}
