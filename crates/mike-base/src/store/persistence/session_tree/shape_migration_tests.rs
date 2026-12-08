use uuid::Uuid;

use super::tree_fixture::{Fixture, row};

const KEY_MIGRATIONS: [&str; 11] = [
    include_str!("../migrations/20261210100000_locations_place_keys.sql"),
    include_str!("../migrations/20261210100001_sessions_fill_machine_trigger.sql"),
    include_str!("../migrations/20261210100002_sessions_machine_backfill.sql"),
    include_str!("../migrations/20261210100003_sessions_machine_fkey.sql"),
    include_str!("../migrations/20261210100004_sessions_location_project_fkey.sql"),
    include_str!("../migrations/20261210100005_sessions_location_machine_fkey.sql"),
    include_str!("../migrations/20261210100006_sessions_located_has_machine.sql"),
    include_str!("../migrations/20261210100007_validate_sessions_machine_fkey.sql"),
    include_str!("../migrations/20261210100008_validate_sessions_location_machine_fkey.sql"),
    include_str!("../migrations/20261210100009_validate_sessions_location_project_fkey.sql"),
    include_str!("../migrations/20261210100010_validate_sessions_located_has_machine.sql"),
];

const VALIDATE_PROJECT_KEY: &str =
    include_str!("../migrations/20261210100009_validate_sessions_location_project_fkey.sql");

const KEYS: [&str; 4] = [
    "sessions_machine_fkey",
    "sessions_location_project_fkey",
    "sessions_location_machine_fkey",
    "sessions_located_has_machine",
];

pub(super) struct BrokenRows {
    null_machine: Uuid,
    mismatched_machine: Uuid,
    dangling_machine: Uuid,
    project: i64,
    location: Uuid,
}

async fn run(fx: &Fixture, sql: &'static str) -> anyhow::Result<()> {
    let mut tx = fx.handle.pool().begin().await?;
    sqlx::raw_sql(sql).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn drop_keys(fx: &Fixture) -> anyhow::Result<()> {
    run(
        fx,
        "ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_machine_fkey;
         ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_location_project_fkey;
         ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_location_machine_fkey;
         ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_located_has_machine;
         DROP TRIGGER IF EXISTS sessions_fill_machine_from_location ON sessions.sessions;",
    )
    .await
}

pub(super) async fn seed_broken_rows(fx: &Fixture) -> anyhow::Result<BrokenRows> {
    let project = fx.project("repair").await?;
    let location = fx.location(project, &fx.root("repair")).await?;
    let placed = Some((project, Some(location), "location"));
    let null_machine = fx.session_on(None, None, placed).await?;
    let mismatched_machine = fx.session_on(Some(fx.other_machine), None, placed).await?;
    let dangling_machine = fx.session_on(Some(Uuid::new_v4()), None, None).await?;
    Ok(BrokenRows {
        null_machine,
        mismatched_machine,
        dangling_machine,
        project,
        location,
    })
}

pub(super) async fn run_key_migrations(fx: &Fixture) -> anyhow::Result<()> {
    for sql in KEY_MIGRATIONS {
        run(fx, sql).await?;
    }
    Ok(())
}

pub(super) async fn assert_repaired(fx: &Fixture, rows: &BrokenRows) -> anyhow::Result<()> {
    let filled = row(fx, rows.null_machine).await?;
    assert_eq!(
        filled.as_ref().and_then(|r| r.machine_uuid),
        Some(fx.machine)
    );
    assert_eq!(filled.and_then(|r| r.location_uuid), Some(rows.location));
    let unlocated = row(fx, rows.mismatched_machine).await?;
    assert_eq!(unlocated.as_ref().and_then(|r| r.location_uuid), None);
    assert_eq!(unlocated.as_ref().map(|r| r.project_id), Some(rows.project));
    assert_eq!(
        unlocated.and_then(|r| r.machine_uuid),
        Some(fx.other_machine)
    );
    let cleared = row(fx, rows.dangling_machine).await?;
    assert_eq!(cleared.and_then(|r| r.machine_uuid), None);
    let validated: Vec<bool> = sqlx::query_scalar(
        "SELECT convalidated FROM pg_constraint
          WHERE conrelid = 'sessions.sessions'::regclass AND conname = ANY($1)",
    )
    .bind(&KEYS[..])
    .fetch_all(fx.handle.pool())
    .await?;
    assert_eq!(validated, vec![true; 4]);
    Ok(())
}

pub(super) async fn project_mismatch_raises(fx: &Fixture) -> anyhow::Result<()> {
    run(
        fx,
        "ALTER TABLE sessions.sessions DROP CONSTRAINT sessions_location_project_fkey",
    )
    .await?;
    let project = fx.project("mismatch").await?;
    let other = fx.project("mismatch-other").await?;
    let location = fx.location(project, &fx.root("mismatch")).await?;
    fx.session_on(
        Some(fx.machine),
        None,
        Some((other, Some(location), "location")),
    )
    .await?;
    run(
        fx,
        "ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_location_project_fkey
             FOREIGN KEY (location_uuid, project_id)
             REFERENCES projects.locations (location_uuid, project_id)
             DEFERRABLE INITIALLY DEFERRED NOT VALID",
    )
    .await?;
    let raised = run(fx, VALIDATE_PROJECT_KEY).await;
    let Err(error) = raised else {
        anyhow::bail!("a located session on another project passed validation");
    };
    assert!(format!("{error:#}").contains("another project than their location"));
    Ok(())
}
