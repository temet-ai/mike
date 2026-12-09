use uuid::Uuid;

use crate::store::persistence::PersistError;

pub async fn machine_by_name_or_uuid<'e, E>(
    executor: E,
    machine: &str,
) -> Result<Option<Uuid>, PersistError>
where
    E: sqlx::PgExecutor<'e>,
{
    if let Ok(uuid) = Uuid::parse_str(machine) {
        return Ok(Some(uuid));
    }
    Ok(sqlx::query_scalar!(
        "SELECT machine_uuid FROM projects.machines WHERE lower(name) = lower($1)",
        machine,
    )
    .fetch_optional(executor)
    .await?)
}

pub async fn upsert_merged_machine(
    tx: &mut sqlx::PgConnection,
    current: Uuid,
    current_name: &str,
    operator_name: Option<String>,
    host_name: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO projects.machines (machine_uuid, name, name_source, host_name)
         SELECT $1,
                COALESCE($3, CASE WHEN EXISTS (SELECT 1 FROM projects.machines
                                                WHERE lower(name) = lower($2) AND machine_uuid <> $1)
                                  THEN $4 ELSE $2 END),
                CASE WHEN $3::text IS NULL THEN 'host' ELSE 'operator' END,
                $5
         ON CONFLICT (machine_uuid) DO UPDATE
            SET name = CASE WHEN EXCLUDED.name_source = 'operator'
                            THEN EXCLUDED.name ELSE projects.machines.name END,
                name_source = CASE WHEN EXCLUDED.name_source = 'operator'
                                   THEN 'operator' ELSE projects.machines.name_source END,
                host_name = COALESCE(projects.machines.host_name, EXCLUDED.host_name)",
        current,
        current_name,
        operator_name,
        super::join::fallback_name(current_name, current),
        host_name
    )
    .execute(tx)
    .await?;
    Ok(())
}
