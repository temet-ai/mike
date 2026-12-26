use sqlx::PgConnection;
use uuid::Uuid;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::session_tree::{SightedVia, admit};

pub(super) async fn session(
    persist: &PersistHandle,
    conn: &mut PgConnection,
    launcher: Option<&str>,
) -> anyhow::Result<(i64, Uuid)> {
    let uuid = Uuid::new_v4();
    let sighting = persist.sighting(uuid, SightedVia::Capture)?;
    let id = admit(&mut *conn, &sighting).await?.session_id;
    if let Some(launcher) = launcher {
        sqlx::query(
            "UPDATE sessions.sessions
                SET kind = 'interactive', kind_rule = 'entrypoint_cli', launcher = $2
              WHERE id = $1",
        )
        .bind(id)
        .bind(launcher)
        .execute(conn)
        .await?;
    }
    Ok((id, uuid))
}

pub(super) async fn without_triggers(conn: &mut PgConnection) -> anyhow::Result<()> {
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(conn)
        .await?;
    Ok(())
}
