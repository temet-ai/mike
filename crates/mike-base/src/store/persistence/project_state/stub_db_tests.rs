use uuid::Uuid;

use super::fixture::Fixture;

async fn delete_stubs(fx: &Fixture) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT projects.delete_path_stub_projects()")
            .fetch_one(fx.handle.pool())
            .await?,
    )
}

async fn exists(fx: &Fixture, project: i64) -> anyhow::Result<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM projects.projects WHERE id = $1)")
            .bind(project)
            .fetch_one(fx.handle.pool())
            .await?,
    )
}

async fn update(fx: &Fixture, sql: &'static str, project: i64, other: i64) -> anyhow::Result<()> {
    sqlx::query(sql)
        .bind(project)
        .bind(other)
        .execute(fx.handle.pool())
        .await?;
    Ok(())
}

#[tokio::test]
async fn stub_delete_keeps_defined_project_awaiting_location() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let defined = fx
        .handle
        .define_knowledge_project("awaiting-location", Uuid::new_v4())
        .await?
        .id;
    let stub = fx.project("stub").await?;
    let named = fx.project("named").await?;
    let pinned = fx.project("pinned").await?;
    let target = fx.project("target").await?;
    let merged = fx.project("merged").await?;
    let used = fx.project("used").await?;
    let name = "UPDATE projects.projects SET custom_name = 'kept' || $2 WHERE id = $1";
    let pin = "UPDATE projects.projects SET pinned = $2 > 0 WHERE id = $1";
    let merge = "UPDATE projects.projects SET merged_into_id = $2 WHERE id = $1";
    update(&fx, name, named, 1).await?;
    update(&fx, pin, pinned, 1).await?;
    update(&fx, merge, merged, target).await?;
    fx.session_on(Some(fx.machine), None, Some((used, None, "operator")))
        .await?;

    let deleted = delete_stubs(&fx).await?;

    assert_eq!(deleted, 1);
    assert!(!exists(&fx, stub).await?);
    for kept in [defined, named, pinned, target, merged, used] {
        assert!(exists(&fx, kept).await?, "project {kept} was deleted");
    }
    Ok(())
}

#[tokio::test]
async fn fresh_database_keeps_sentinel_after_stub_delete() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let home = fx
        .handle
        .ensure_machine_home_location(fx.machine, &fx.root("home"))
        .await?;

    delete_stubs(&fx).await?;

    assert!(exists(&fx, fx.sentinel).await?);
    assert_eq!(fx.handle.sentinel_project_id().await?, fx.sentinel);
    assert!(home.is_some());
    let machine_projects: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM projects.projects WHERE project_path = $1",
    )
    .bind(format!("machine:{}", fx.machine))
    .fetch_one(fx.handle.pool())
    .await?;
    assert_eq!(machine_projects, 1);
    Ok(())
}

async fn seed_references(fx: &Fixture) -> anyhow::Result<Vec<(&'static str, i64)>> {
    let pool = fx.handle.pool();
    let lesson = fx.project("ref-lesson").await?;
    sqlx::query(
        "INSERT INTO memory.lessons (kind_id, text, project_id)
         SELECT id, 'kept by a lesson', $1 FROM memory.lesson_kinds WHERE code = 'correction'",
    )
    .bind(lesson)
    .execute(pool)
    .await?;
    let session = fx.project("ref-session").await?;
    fx.session_on(Some(fx.machine), None, Some((session, None, "operator")))
        .await?;
    let location = fx.project("ref-location").await?;
    fx.location(location, &fx.root("ref/location")).await?;
    let former = fx.project("ref-former-name").await?;
    sqlx::query("INSERT INTO projects.project_former_names (project_id, name) VALUES ($1, 'old')")
        .bind(former)
        .execute(pool)
        .await?;
    let rule = fx.project("ref-rule").await?;
    let fleet = fx.project("ref-fleet").await?;
    let run = fx.project("ref-run").await?;
    let mut tx = pool.begin().await?;
    super::mark_scope_writer(&mut tx).await?;
    sqlx::query(
        "INSERT INTO rules.rules (uuid, kind_id, value, action_id, source_id, project_id)
         SELECT gen_random_uuid(), (SELECT min(id) FROM rules.kinds), 'v',
                (SELECT min(id) FROM rules.actions), (SELECT min(id) FROM rules.sources), $1",
    )
    .bind(rule)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO launch.fleets (slug, project_path, project_id) VALUES ('ps-ref', '/nowhere', $1)")
        .bind(fleet)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO launch.runs (run_id, backend, project_id) VALUES ('ps-ref-run', 'claude', $1)")
        .bind(run)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(vec![
        ("memory.lessons", lesson),
        ("sessions.sessions", session),
        ("projects.locations", location),
        ("projects.project_former_names", former),
        ("rules.rules", rule),
        ("launch.fleets", fleet),
        ("launch.runs", run),
    ])
}

#[tokio::test]
async fn stub_delete_covers_every_fk_to_projects() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let referenced = seed_references(&fx).await?;
    let stub = fx.project("ref-none").await?;
    let fk_tables: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT c.conrelid::regclass::text FROM pg_constraint c
          WHERE c.contype = 'f' AND c.confrelid = 'projects.projects'::regclass",
    )
    .fetch_all(fx.handle.pool())
    .await?;

    let deleted = delete_stubs(&fx).await?;

    assert_eq!(deleted, 1);
    assert!(!exists(&fx, stub).await?);
    for (table, project) in referenced {
        assert!(fk_tables.iter().any(|fk| fk == table), "{table} has no foreign key");
        assert!(exists(&fx, project).await?, "a project referenced from {table} was deleted");
    }
    Ok(())
}
