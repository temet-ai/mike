use uuid::Uuid;

use super::SourceInput;
use crate::knowledge_scan::sync::encode_project_dir;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::project_state::mark_scope_writer;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

pub(super) type Kind = (Option<String>, Option<String>, Option<String>);

pub(super) async fn location(
    handle: &PersistHandle,
    project: i64,
    machine: Uuid,
    root: &str,
) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO projects.locations(project_id, machine_uuid, root_path)
         VALUES ($1, $2, $3) RETURNING location_uuid",
    )
    .bind(project)
    .bind(machine)
    .bind(root)
    .fetch_one(handle.pool())
    .await?)
}

pub(super) async fn registered(
    handle: &PersistHandle,
    location: Uuid,
    name: &str,
    root: &str,
) -> anyhow::Result<Uuid> {
    let input = SourceInput {
        location_uuid: location,
        name: name.to_owned(),
        root_path: root.to_owned(),
    };
    let slot = handle
        .knowledge()
        .register_knowledge_sources(std::slice::from_ref(&input))
        .await?
        .pop()
        .flatten()
        .ok_or_else(|| anyhow::anyhow!("{name} was not registered"))?;
    Ok(slot.source_uuid)
}

async fn inserted(
    handle: &PersistHandle,
    location: Option<Uuid>,
    name: &str,
    root: &str,
) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.knowledge_sources(location_uuid, name, root_path)
         VALUES ($1, $2, $3) RETURNING source_uuid",
    )
    .bind(location)
    .bind(name)
    .bind(root)
    .fetch_one(handle.pool())
    .await?)
}

pub(super) async fn effective_root(
    handle: &PersistHandle,
    source: Uuid,
) -> anyhow::Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT effective_root FROM memory.knowledge_source_roots WHERE source_uuid = $1",
    )
    .bind(source)
    .fetch_one(handle.pool())
    .await?)
}

async fn stored_root(handle: &PersistHandle, source: Uuid) -> anyhow::Result<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT root_path FROM memory.knowledge_sources WHERE source_uuid = $1")
            .bind(source)
            .fetch_one(handle.pool())
            .await?,
    )
}

pub(super) async fn kind_of(handle: &PersistHandle, source: Uuid) -> anyhow::Result<Kind> {
    Ok(sqlx::query_as(
        "SELECT root_kind, rel_root, memory_base FROM memory.knowledge_sources
          WHERE source_uuid = $1",
    )
    .bind(source)
    .fetch_one(handle.pool())
    .await?)
}

pub(super) fn kind(root_kind: &str, rel_root: Option<&str>, memory_base: Option<&str>) -> Kind {
    (
        Some(root_kind.to_owned()),
        rel_root.map(str::to_owned),
        memory_base.map(str::to_owned),
    )
}

async fn assert_roots(handle: &PersistHandle, expected: &[(Uuid, &str)]) -> anyhow::Result<()> {
    for (source, root) in expected {
        assert_eq!(
            effective_root(handle, *source).await?.as_deref(),
            Some(*root),
            "{source}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn knowledge_roots_follow_move_for_checkout_memory_worktree_and_outside() -> anyhow::Result<()>
{
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let project = seed_project(handle.pool(), "/test/knowledge-roots").await?;
    let machine = Uuid::new_v4();
    crate::store::persistence::test_support::seed_machine(handle.pool(), machine).await?;
    let main = location(&handle, project, machine, "/work/old").await?;
    let tree = location(&handle, project, machine, "/work/old/.claude/worktrees/wt").await?;
    let skills = registered(&handle, main, "skills", "/work/old/.claude/skills").await?;
    let memory = registered(
        &handle,
        main,
        "claude-memory",
        "/home/u/.claude/projects/-work-old/memory",
    )
    .await?;
    let tree_memory = registered(
        &handle,
        tree,
        "claude-memory",
        "/home/u/.claude/projects/-work-old--claude-worktrees-wt/memory",
    )
    .await?;
    let outside = registered(&handle, main, "notes", "/elsewhere/notes").await?;
    assert_roots(
        &handle,
        &[
            (skills, "/work/old/.claude/skills"),
            (memory, "/home/u/.claude/projects/-work-old/memory"),
            (
                tree_memory,
                "/home/u/.claude/projects/-work-old--claude-worktrees-wt/memory",
            ),
            (outside, "/elsewhere/notes"),
        ],
    )
    .await?;

    handle.move_location(main, "/work/new").await?;
    let moved = [
        (skills, "/work/new/.claude/skills"),
        (memory, "/home/u/.claude/projects/-work-new/memory"),
        (
            tree_memory,
            "/home/u/.claude/projects/-work-new--claude-worktrees-wt/memory",
        ),
        (outside, "/elsewhere/notes"),
    ];
    assert_roots(&handle, &moved).await?;
    db.cleanup().await
}

#[tokio::test]
async fn knowledge_source_inserted_by_old_scanner_is_classified() -> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let project = seed_project(handle.pool(), "/test/old-scanner").await?;
    let machine = Uuid::new_v4();
    crate::store::persistence::test_support::seed_machine(handle.pool(), machine).await?;
    let at = location(&handle, project, machine, "/work/app").await?;
    let memory_root = "/home/u/.claude/projects/-work-app/memory";
    let cases = [
        (
            Some(at),
            "instructions",
            "/work/app",
            kind("checkout", Some(""), None),
        ),
        (
            Some(at),
            "skills",
            "/work/app/.claude/skills/",
            kind("checkout", Some(".claude/skills"), None),
        ),
        (
            Some(at),
            "claude-memory",
            memory_root,
            kind("claude_memory", None, Some("/home/u/.claude/projects")),
        ),
        (
            Some(at),
            "notes",
            "/work/application/notes",
            kind("absolute", None, None),
        ),
        (
            None,
            "rules",
            "/home/u/.claude/rules",
            kind("absolute", None, None),
        ),
    ];
    for (owner, name, root, expected) in cases {
        let source = inserted(&handle, owner, name, root).await?;
        assert_eq!(kind_of(&handle, source).await?, expected, "{name}");
        let effective = effective_root(&handle, source).await?;
        assert_eq!(
            effective.as_deref(),
            Some(root.trim_end_matches('/')),
            "{name}"
        );
    }
    db.cleanup().await
}

#[tokio::test]
async fn old_scanner_reroot_of_classified_source_is_reclassified() -> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let project = seed_project(handle.pool(), "/test/reroot").await?;
    let machine = Uuid::new_v4();
    crate::store::persistence::test_support::seed_machine(handle.pool(), machine).await?;
    let at = location(&handle, project, machine, "/work/app").await?;
    let source = registered(&handle, at, "skills", "/work/app/.claude/skills").await?;
    assert_eq!(
        kind_of(&handle, source).await?,
        kind("checkout", Some(".claude/skills"), None)
    );
    assert_eq!(stored_root(&handle, source).await?, None);

    sqlx::query("UPDATE memory.knowledge_sources SET root_path = $2 WHERE source_uuid = $1")
        .bind(source)
        .bind("/elsewhere/skills")
        .execute(handle.pool())
        .await?;
    assert_eq!(
        kind_of(&handle, source).await?,
        kind("absolute", None, None)
    );
    assert_eq!(
        effective_root(&handle, source).await?.as_deref(),
        Some("/elsewhere/skills")
    );

    let mut tx = handle.pool().begin().await?;
    mark_scope_writer(&mut tx).await?;
    sqlx::query("UPDATE memory.knowledge_sources SET root_path = $2 WHERE source_uuid = $1")
        .bind(source)
        .bind("/work/app/docs")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    assert_eq!(
        kind_of(&handle, source).await?,
        kind("absolute", None, None)
    );
    db.cleanup().await
}

#[tokio::test]
async fn null_knowledge_roots_check_refuses_absolute_without_path_and_checkout_with_path()
-> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let project = seed_project(handle.pool(), "/test/null-roots").await?;
    let machine = Uuid::new_v4();
    crate::store::persistence::test_support::seed_machine(handle.pool(), machine).await?;
    let at = location(&handle, project, machine, "/work/app").await?;

    let refused = sqlx::query(
        "INSERT INTO memory.knowledge_sources(location_uuid, name, root_path, root_kind)
         VALUES ($1, 'notes', NULL, 'absolute')",
    )
    .bind(at)
    .execute(handle.pool())
    .await;
    let Err(sqlx::Error::Database(refusal)) = refused else {
        anyhow::bail!("an absolute source without a path was stored: {refused:?}");
    };
    assert_eq!(
        refusal.constraint(),
        Some("knowledge_sources_root_path_absolute_only")
    );

    let source = inserted(&handle, Some(at), "skills", "/work/app/.claude/skills").await?;
    assert_eq!(
        kind_of(&handle, source).await?,
        kind("checkout", Some(".claude/skills"), None)
    );
    assert_eq!(stored_root(&handle, source).await?, None);
    assert_eq!(
        effective_root(&handle, source).await?.as_deref(),
        Some("/work/app/.claude/skills")
    );
    db.cleanup().await
}

#[tokio::test]
async fn claude_project_dir_matches_encode_project_dir() -> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let cases = [
        "/mnt/data/projects/temet/temet-proxy",
        "/Users/dawid/projects/temet/mike/.claude/worktrees/issue-627",
        "/home/u/My Project (copy)/src",
        "/private/tmp/claude-501/-Users-x/a_b.c~d",
        "/home/u/naïve/über/日本",
        "/trailing/slash/",
        "",
    ];
    for root in cases {
        let encoded: String = sqlx::query_scalar("SELECT projects.claude_project_dir($1)")
            .bind(root)
            .fetch_one(handle.pool())
            .await?;
        assert_eq!(encoded, encode_project_dir(root), "{root}");
    }
    db.cleanup().await
}
