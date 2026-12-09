use uuid::Uuid;

use super::*;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_machine};

#[tokio::test]
async fn migrate_check_prints_machine_builds() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(persist.pool(), Uuid::new_v4()).await?;
    sqlx::query(
        "INSERT INTO state.boots (machine_uuid, boot_generation, build_sha, migration_version,
                                  db_tier, heartbeat_at, known_roles)
         VALUES ($1, $2, 'abcdef0123456789', 20200101000000, 'shared', now(), '{}')",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .execute(persist.pool())
    .await?;
    let builds = machine_builds(persist.pool()).await?;
    let lines = render(&builds);
    let ours = lines
        .iter()
        .find(|line| line.contains("abcdef012345"))
        .ok_or_else(|| anyhow::anyhow!("no line for the seeded machine: {lines:?}"))?;
    assert!(ours.contains("binary max 20200101000000"), "{ours}");
    assert!(ours.contains("AHEAD"), "{ours}");
    Ok(())
}
