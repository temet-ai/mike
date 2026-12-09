use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::web_repo::WebPersist as _;
use uuid::Uuid;

use super::ProjectMergeError;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{
    TestDbHandle, acquire_ephemeral_db, seed_project, seed_two_sessions,
};

struct Db {
    _db: TestDbHandle,
    handle: PersistHandle,
    machine: Uuid,
}

async fn db() -> anyhow::Result<Db> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let machine = Uuid::new_v4();
    crate::store::persistence::test_support::seed_machine(handle.pool(), machine).await?;
    handle.set_host_machine(machine);
    Ok(Db {
        _db: db,
        handle,
        machine,
    })
}

async fn project_of(handle: &PersistHandle, session: Uuid) -> anyhow::Result<(i64, String)> {
    Ok(sqlx::query_as(
        "SELECT project_id, project_resolution FROM sessions.sessions WHERE session_uuid = $1",
    )
    .bind(session)
    .fetch_one(handle.pool())
    .await?)
}

async fn uuid_of(handle: &PersistHandle, project: i64) -> anyhow::Result<Uuid> {
    Ok(
        sqlx::query_scalar("SELECT project_uuid FROM projects.projects WHERE id = $1")
            .bind(project)
            .fetch_one(handle.pool())
            .await?,
    )
}

async fn location(db: &Db, project: i64, root: &str) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO projects.locations (project_id, machine_uuid, root_path, replacement_done_at)
         VALUES ($1, $2, $3, now()) RETURNING location_uuid",
    )
    .bind(project)
    .bind(db.machine)
    .bind(root)
    .fetch_one(db.handle.pool())
    .await?)
}

async fn seed_scoped_rows(handle: &PersistHandle, project: i64) -> anyhow::Result<()> {
    sqlx::query(
        "WITH r AS (
           INSERT INTO rules.rules (uuid, kind_id, value, action_id, source_id, project_id)
           SELECT gen_random_uuid(), k.id, 'x', a.id, s.id, $1
             FROM rules.kinds k, rules.actions a, rules.sources s LIMIT 1
         ), run AS (
           INSERT INTO launch.runs (run_id, backend, project_id) VALUES ('merge-run', 'test', $1)
         )
         INSERT INTO launch.fleets (slug, project_path, project_id) VALUES ('merge-fleet', '/src/wt', $1)",
    )
    .bind(project)
    .execute(handle.pool())
    .await?;
    Ok(())
}

async fn count(handle: &PersistHandle, sql: &'static str, project: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(sql)
        .bind(project)
        .fetch_one(handle.pool())
        .await?)
}

#[tokio::test]
async fn merge_moves_rules_fleets_runs_and_topics() -> anyhow::Result<()> {
    let db = db().await?;
    let handle = &db.handle;
    let main = seed_project(handle.pool(), "/src/app").await?;
    let worktree = seed_project(handle.pool(), "/src/wt").await?;
    seed_scoped_rows(handle, worktree).await?;
    sqlx::query(
        "INSERT INTO memory.recall_topics (project_id, topic, mapped, seen_at) VALUES
           ($1, 'shared', 'from-source', now() - interval '2 hours'),
           ($1, 'only-source', 'kept', now()),
           ($2, 'shared', NULL, now())",
    )
    .bind(worktree)
    .bind(main)
    .execute(handle.pool())
    .await?;

    handle
        .web()
        .merge_project_into(&worktree.to_string(), uuid_of(handle, main).await?)
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;

    for (table, sql) in [
        (
            "rules.rules",
            "SELECT count(*) FROM rules.rules WHERE project_id = $1",
        ),
        (
            "launch.fleets",
            "SELECT count(*) FROM launch.fleets WHERE project_id = $1",
        ),
        (
            "launch.runs",
            "SELECT count(*) FROM launch.runs WHERE project_id = $1",
        ),
    ] {
        assert_eq!(count(handle, sql, main).await?, 1, "{table}");
        assert_eq!(count(handle, sql, worktree).await?, 0, "{table}");
    }
    let topics: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT topic, mapped FROM memory.recall_topics WHERE project_id = $1 ORDER BY topic",
    )
    .bind(main)
    .fetch_all(handle.pool())
    .await?;
    assert_eq!(
        topics,
        vec![
            ("only-source".to_string(), Some("kept".to_string())),
            ("shared".to_string(), Some("from-source".to_string())),
        ]
    );
    let left = "SELECT count(*) FROM memory.recall_topics WHERE project_id = $1";
    assert_eq!(count(handle, left, worktree).await?, 0);
    assert!(matches!(
        handle
            .web()
            .merge_project_into(&main.to_string(), uuid_of(handle, main).await?)
            .await,
        Err(ProjectMergeError::SameProject)
    ));
    Ok(())
}

#[tokio::test]
async fn merge_keeps_session_resolution_then_deeper_location_replaces() -> anyhow::Result<()> {
    let db = db().await?;
    let handle = &db.handle;
    let main = seed_project(handle.pool(), "/src/app").await?;
    let source = seed_project(handle.pool(), "/src/side").await?;
    let outer = location(&db, source, "/src/side").await?;
    let sessions = [Uuid::new_v4(), Uuid::new_v4()];
    seed_two_sessions(
        handle.pool(),
        &sessions[0].to_string(),
        &sessions[1].to_string(),
        source,
    )
    .await?;
    sqlx::query(
        "UPDATE sessions.sessions
            SET project_resolution = 'location', location_uuid = $2, machine_uuid = $3,
                cwd = '/src/side/deep/x'
          WHERE session_uuid = ANY($1)",
    )
    .bind(sessions.to_vec())
    .bind(outer)
    .bind(db.machine)
    .execute(handle.pool())
    .await?;

    let merged = handle
        .web()
        .merge_project_into("/src/side", uuid_of(handle, main).await?)
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    assert_eq!(merged.sessions_moved, 2);
    assert_eq!(
        project_of(handle, sessions[0]).await?,
        (main, "location".into())
    );

    let deeper = handle
        .add_location(main, db.machine, "/src/side/deep")
        .await?
        .location()
        .ok_or_else(|| anyhow::anyhow!("the deeper location was refused"))?;
    let placed: (Option<Uuid>, i64) = sqlx::query_as(
        "SELECT location_uuid, project_id FROM sessions.sessions WHERE session_uuid = $1",
    )
    .bind(sessions[1])
    .fetch_one(handle.pool())
    .await?;
    assert_eq!(placed, (Some(deeper), main));
    let listed: Vec<String> = handle
        .launch()
        .list_projects()
        .await?
        .into_iter()
        .map(|row| row.project_path)
        .collect();
    assert!(!listed.contains(&"/src/side".to_string()));
    Ok(())
}

#[tokio::test]
async fn merge_carries_check_commands_and_keeps_the_survivors() -> anyhow::Result<()> {
    use crate::store::persistence::project_state::{CheckKind, CheckSetter};
    let db = db().await?;
    let handle = &db.handle;
    let survivor = seed_project(handle.pool(), "/src/checks-main").await?;
    let merged = seed_project(handle.pool(), "/src/checks-wt").await?;
    handle
        .set_project_check(
            survivor,
            CheckKind::Test,
            "make test",
            CheckSetter::Operator,
        )
        .await?;
    handle
        .set_project_check(merged, CheckKind::Test, "cargo test", CheckSetter::Operator)
        .await?;
    handle
        .set_project_check(merged, CheckKind::Lint, "make lint", CheckSetter::Fleet)
        .await?;

    handle
        .web()
        .merge_project_into(&merged.to_string(), uuid_of(handle, survivor).await?)
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;

    let checks = handle.project_checks(survivor).await?;
    assert_eq!(
        checks.test.map(|check| check.command).as_deref(),
        Some("make test")
    );
    assert_eq!(
        checks.lint.map(|check| (check.command, check.set_by)),
        Some(("make lint".to_owned(), CheckSetter::Fleet))
    );
    Ok(())
}
