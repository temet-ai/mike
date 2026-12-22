use uuid::Uuid;

use super::handle::TEST_HOST_MACHINE;
use crate::store::persistence::PersistError;
use crate::store::persistence::session_tree::{Admission, SightedVia, Sighting, admit};

pub async fn ensure_test_machine(conn: &mut sqlx::PgConnection) -> Result<Uuid, PersistError> {
    sqlx::query!(
        "INSERT INTO projects.machines (machine_uuid, name, host_name)
         VALUES ($1, 'mike-test-host', 'mike-test-host')
         ON CONFLICT DO NOTHING",
        TEST_HOST_MACHINE,
    )
    .execute(conn)
    .await?;
    Ok(TEST_HOST_MACHINE)
}

pub async fn ensure_host_machine(conn: &mut sqlx::PgConnection, host: Uuid) -> anyhow::Result<()> {
    sqlx::query!(
        "INSERT INTO projects.machines (machine_uuid, name, host_name)
         VALUES ($1, $2, $2)
         ON CONFLICT DO NOTHING",
        host,
        format!("test-host-{host}"),
    )
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn admit_test_session(
    conn: &mut sqlx::PgConnection,
    session_id: &str,
    project_id: Option<i64>,
    message_count: Option<i32>,
) -> Result<Admission, PersistError> {
    let session_uuid = session_id
        .parse::<Uuid>()
        .map_err(|_| PersistError::InvalidSessionId(session_id.to_owned()))?;
    let machine_uuid = ensure_test_machine(&mut *conn).await?;
    let sighting = Sighting {
        session_uuid,
        machine_uuid,
        project_id: None,
        cwd: None,
        via: SightedVia::Capture,
        admits: false,
        first: crate::session_state::FirstSight::default(),
    }
    .with_project(project_id)
    .with_message_count(message_count);
    admit(conn, &sighting).await
}

pub async fn resolve_session_id(
    conn: &mut sqlx::PgConnection,
    session_id: &str,
    project_id: Option<i64>,
    message_count: Option<i32>,
) -> Result<i64, PersistError> {
    Ok(
        admit_test_session(conn, session_id, project_id, message_count)
            .await?
            .session_id,
    )
}
