use std::collections::HashSet;

use uuid::Uuid;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_machine, seed_project};

async fn covered_lesson(
    handle: &PersistHandle,
    project_id: i64,
    topic: &str,
    file: &str,
) -> anyhow::Result<i64> {
    let row = handle
        .lessons()
        .create_lesson_with_topic(NewLessonWrite {
            project_id,
            kind: "convention",
            text: &format!("say {topic} once, as {file} has it"),
            topic: Some(topic),
            source_turn_id: None,
            agent_id: None,
            session_db_id: None,
            request_id: None,
        })
        .await?;
    sqlx::query(
        "UPDATE memory.lessons
            SET placement_covered_by = $2, placed_at = now(), placement_reason = 'covered',
                placement_id = (SELECT id FROM memory.lesson_placements WHERE code = 'nowhere')
          WHERE id = $1",
    )
    .bind(row.id)
    .bind(file)
    .execute(handle.pool())
    .await?;
    Ok(row.id)
}

async fn file(handle: &PersistHandle, source: Uuid, path: &str, head: &str) -> anyhow::Result<()> {
    sqlx::query(
        "WITH document AS (
             INSERT INTO memory.knowledge_documents (source_uuid, relative_path)
             VALUES ($1, $2) RETURNING document_uuid
         )
         INSERT INTO memory.knowledge_revisions
                (document_uuid, title, body, content_hash, kind, metadata)
         SELECT document_uuid, $2, $2, md5($2 || $3), 'instructions', $3::jsonb FROM document",
    )
    .bind(source)
    .bind(path)
    .bind(head)
    .execute(handle.pool())
    .await?;
    sqlx::query(
        "UPDATE memory.knowledge_documents d SET current_revision = r.id
           FROM memory.knowledge_revisions r
          WHERE r.document_uuid = d.document_uuid AND d.source_uuid = $1",
    )
    .bind(source)
    .execute(handle.pool())
    .await?;
    Ok(())
}

async fn own_rules(handle: &PersistHandle, machine: Uuid) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.knowledge_sources (machine_uuid, name, root_kind, root_path)
         VALUES ($1, 'rules', 'absolute', '/home/dev/.claude/rules') RETURNING source_uuid",
    )
    .bind(machine)
    .fetch_one(handle.pool())
    .await?)
}

async fn checkout(
    handle: &PersistHandle,
    machine: Uuid,
    project: i64,
    root: &str,
) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "WITH place AS (
             INSERT INTO projects.locations (project_id, machine_uuid, root_path)
             VALUES ($1, $2, $3) RETURNING location_uuid
         )
         INSERT INTO memory.knowledge_sources (location_uuid, name, root_kind, rel_root)
         SELECT location_uuid, 'instructions', 'checkout', '' FROM place RETURNING source_uuid",
    )
    .bind(project)
    .bind(machine)
    .bind(root)
    .fetch_one(handle.pool())
    .await?)
}

async fn covered_on(handle: &PersistHandle, machine: Uuid) -> anyhow::Result<HashSet<i64>> {
    handle.set_host_machine(machine);
    Ok(handle.lessons().shared_lessons_covered_here().await?)
}

struct Files {
    handle: PersistHandle,
    here: Uuid,
    no_project: i64,
    home: i64,
    app: i64,
    own_rules: Uuid,
}

async fn files(handle: PersistHandle) -> anyhow::Result<Files> {
    let here = Uuid::new_v4();
    seed_machine(handle.pool(), here).await?;
    let app = seed_project(handle.pool(), "/work/app").await?;
    let app_files = checkout(&handle, here, app, "/work/app").await?;
    let own_rules = own_rules(&handle, here).await?;
    for (path, head) in [
        ("own.md", "{}"),
        ("app.md", "{}"),
        ("deleted-in-app.md", "{}"),
        ("some-files.md", r#"{"paths": ["**/*.rs"]}"#),
        ("feedback-note.md", "{}"),
    ] {
        file(&handle, own_rules, path, head).await?;
    }
    for path in [".claude/rules/app.md", ".claude/rules/deleted-in-app.md"] {
        file(&handle, app_files, path, "{}").await?;
    }
    sqlx::query(
        "UPDATE memory.knowledge_documents SET deleted_at = now()
          WHERE source_uuid = $1 AND relative_path = '.claude/rules/deleted-in-app.md'",
    )
    .bind(app_files)
    .execute(handle.pool())
    .await?;
    handle.ensure_home_location(here, "/home/dev").await?;
    let (no_project, home) = sqlx::query_as(
        "SELECT projects.sentinel_id(), project_id FROM projects.locations
          WHERE machine_uuid = $1 AND root_path = '/home/dev'",
    )
    .bind(here)
    .fetch_one(handle.pool())
    .await?;
    Ok(Files {
        handle,
        here,
        no_project,
        home,
        app,
        own_rules,
    })
}

#[tokio::test]
async fn shared_lessons_covered_here_follows_the_users_own_rules_on_the_machine()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let f = files(db.persist().await?).await?;
    let own = ".claude/rules/own.md";
    let of_no_project = covered_lesson(&f.handle, f.no_project, "shared:a", own).await?;
    let of_the_home = covered_lesson(&f.handle, f.home, "shared:b", own).await?;
    for (project, topic, path) in [
        (f.no_project, "shared:c", ".claude/rules/some-files.md"),
        (f.no_project, "shared:d", ".claude/rules/gone.md"),
        (f.no_project, "shared:e", ".claude/agents/reviewer.md"),
        (f.no_project, "shared:f", "feedback-note.md"),
        (f.no_project, "shared:g", ".claude/rules/app.md"),
        (f.no_project, "shared:j", ".claude/rules/deleted-in-app.md"),
        (f.app, "shared:h", own),
        (f.no_project, "own topic", own),
    ] {
        covered_lesson(&f.handle, project, topic, path).await?;
    }
    let to_write = covered_lesson(&f.handle, f.no_project, "shared:i", own).await?;
    sqlx::query(
        "UPDATE memory.lessons SET placement_id =
                (SELECT id FROM memory.lesson_placements WHERE code = 'rule') WHERE id = $1",
    )
    .bind(to_write)
    .execute(f.handle.pool())
    .await?;

    assert_eq!(
        covered_on(&f.handle, f.here).await?,
        HashSet::from([of_no_project, of_the_home])
    );
    let elsewhere = Uuid::new_v4();
    seed_machine(f.handle.pool(), elsewhere).await?;
    assert_eq!(covered_on(&f.handle, elsewhere).await?, HashSet::new());
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn shared_lessons_covered_here_after_a_failed_scan_go_out() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let f = files(db.persist().await?).await?;
    covered_lesson(&f.handle, f.no_project, "shared:a", ".claude/rules/own.md").await?;
    sqlx::query(
        "UPDATE memory.knowledge_sources
            SET last_failure = 'the folder is gone', last_failure_at = now(),
                last_failure_generation = generation
          WHERE source_uuid = $1",
    )
    .bind(f.own_rules)
    .execute(f.handle.pool())
    .await?;

    assert_eq!(covered_on(&f.handle, f.here).await?, HashSet::new());
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn shared_lessons_covered_here_with_other_text_on_a_second_machine_go_out()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let f = files(db.persist().await?).await?;
    let second = Uuid::new_v4();
    seed_machine(f.handle.pool(), second).await?;
    let second_rules = own_rules(&f.handle, second).await?;
    file(&f.handle, second_rules, "own.md", "{}").await?;
    let changed = r#"{"title": "changed"}"#;
    file(&f.handle, second_rules, "feedback-note.md", changed).await?;
    let same = covered_lesson(&f.handle, f.no_project, "shared:a", ".claude/rules/own.md").await?;
    covered_lesson(
        &f.handle,
        f.no_project,
        "shared:b",
        ".claude/rules/feedback-note.md",
    )
    .await?;

    let on_both = [
        covered_on(&f.handle, f.here).await?,
        covered_on(&f.handle, second).await?,
    ];

    assert_eq!(on_both, [HashSet::from([same]), HashSet::from([same])]);
    db.cleanup().await?;
    Ok(())
}
