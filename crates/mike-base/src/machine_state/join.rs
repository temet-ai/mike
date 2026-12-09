use uuid::Uuid;

use super::Capability;
use crate::llm::model_ref::Provider;
use crate::store::persistence::{PersistError, PersistHandle};

pub async fn host_name() -> String {
    tokio::process::Command::new("hostname")
        .output()
        .await
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

pub fn fallback_name(host: &str, machine_uuid: Uuid) -> String {
    let simple = machine_uuid.simple().to_string();
    format!("{host}-{}", &simple[..4])
}

pub async fn join(
    persist: &PersistHandle,
    machine_uuid: Uuid,
    known_roles: &[&str],
) -> Result<Uuid, PersistError> {
    let host = host_name().await;
    join_as(persist, machine_uuid, &host, known_roles).await
}

pub async fn join_as(
    persist: &PersistHandle,
    machine_uuid: Uuid,
    host: &str,
    known_roles: &[&str],
) -> Result<Uuid, PersistError> {
    let mut tx = persist.pool().begin().await?;
    write_machine_row(&mut tx, machine_uuid, host).await?;
    write_provider_rows(&mut tx, machine_uuid).await?;
    delete_unknown_leases(&mut tx, machine_uuid, known_roles).await?;
    tx.commit().await?;
    persist.set_host_machine(machine_uuid);
    Ok(machine_uuid)
}

async fn write_machine_row(
    tx: &mut sqlx::PgConnection,
    machine_uuid: Uuid,
    host: &str,
) -> Result<(), PersistError> {
    sqlx::query!(
        "INSERT INTO projects.machines(machine_uuid, name, host_name)
         SELECT $1,
                CASE WHEN EXISTS (SELECT 1 FROM projects.machines
                                   WHERE lower(name) = lower($2) AND machine_uuid <> $1)
                     THEN $3 ELSE $2 END,
                $2
         ON CONFLICT (machine_uuid) DO UPDATE
            SET host_name = COALESCE(projects.machines.host_name, EXCLUDED.host_name)",
        machine_uuid,
        host,
        fallback_name(host, machine_uuid),
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn write_provider_rows(
    tx: &mut sqlx::PgConnection,
    machine_uuid: Uuid,
) -> Result<(), PersistError> {
    let providers: Vec<String> = Provider::ALL
        .into_iter()
        .map(|provider| Capability::Provider(provider).as_str().to_owned())
        .collect();
    let oks = vec![true; providers.len()];
    let details: Vec<Option<String>> = vec![None; providers.len()];
    super::store::upsert_capabilities(&mut *tx, machine_uuid, &providers, &oks, &details).await?;
    sqlx::query!(
        "DELETE FROM projects.machine_capabilities
          WHERE machine_uuid = $1 AND capability LIKE 'provider:%'
            AND capability <> ALL($2::text[])",
        machine_uuid,
        &providers[..],
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn delete_unknown_leases(
    tx: &mut sqlx::PgConnection,
    machine_uuid: Uuid,
    known_roles: &[&str],
) -> Result<(), PersistError> {
    let roles: Vec<String> = known_roles.iter().map(|role| (*role).to_owned()).collect();
    sqlx::query!(
        "DELETE FROM llm.worker_leases WHERE machine_uuid = $1 AND role <> ALL($2::text[])",
        machine_uuid,
        &roles[..],
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}
