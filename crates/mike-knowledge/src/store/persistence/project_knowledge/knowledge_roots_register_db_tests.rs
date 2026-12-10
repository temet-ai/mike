use uuid::Uuid;

use super::SourceInput;
use super::knowledge_roots_db_tests::{effective_root, kind, kind_of, location};
use crate::knowledge_scan::sync::encode_project_dir;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::test_support::{TestDb, TestDbHandle, seed_machine, seed_project};

const CLAUDE_PROJECTS: &str = "/home/u/.claude/projects";

struct Fixture {
    _db: TestDbHandle,
    handle: PersistHandle,
    machine: Uuid,
    tag: String,
}

async fn fixture() -> anyhow::Result<Option<Fixture>> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    let db = test_db.acquire_shared().await?;
    let handle = db.persist().await?;
    let machine = seed_machine(handle.pool(), Uuid::new_v4()).await?;
    Ok(Some(Fixture {
        _db: db,
        handle,
        machine,
        tag: Uuid::new_v4().simple().to_string(),
    }))
}

impl Fixture {
    fn root(&self, tail: &str) -> String {
        format!("/w/{}/{tail}", self.tag)
    }

    fn memory(&self, root: &str) -> String {
        format!("{CLAUDE_PROJECTS}/{}/memory", encode_project_dir(root))
    }

    async fn place(&self, label: &str, root: &str) -> anyhow::Result<Uuid> {
        let project =
            seed_project(self.handle.pool(), &format!("/test/{}-{label}", self.tag)).await?;
        location(&self.handle, project, self.machine, root).await
    }

    async fn register(&self, at: Uuid, sources: &[(&str, String)]) -> anyhow::Result<Vec<Uuid>> {
        let inputs: Vec<SourceInput> = sources
            .iter()
            .map(|(name, root)| SourceInput {
                location_uuid: at,
                name: (*name).to_owned(),
                root_path: root.clone(),
            })
            .collect();
        let slots = self
            .handle
            .knowledge()
            .register_knowledge_sources(&inputs)
            .await?;
        slots
            .into_iter()
            .map(|slot| {
                slot.map(|registered| registered.source_uuid)
                    .ok_or_else(|| anyhow::anyhow!("a source was not registered"))
            })
            .collect()
    }

    async fn source_of(&self, at: Uuid, name: &str) -> anyhow::Result<Uuid> {
        Ok(sqlx::query_scalar(
            "SELECT source_uuid FROM memory.knowledge_sources
              WHERE location_uuid = $1 AND name = $2",
        )
        .bind(at)
        .bind(name)
        .fetch_one(self.handle.pool())
        .await?)
    }

    async fn stored_root(&self, source: Uuid) -> anyhow::Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT root_path FROM memory.knowledge_sources WHERE source_uuid = $1",
        )
        .bind(source)
        .fetch_one(self.handle.pool())
        .await?)
    }

    async fn insert_null_root(
        &self,
        at: Uuid,
        name: &str,
        kind: &str,
        rel_root: Option<&str>,
        memory_base: Option<&str>,
    ) -> anyhow::Result<Uuid> {
        Ok(sqlx::query_scalar(
            "INSERT INTO memory.knowledge_sources(location_uuid, name, root_path, root_kind,
                                                  rel_root, memory_base)
             VALUES ($1, $2, NULL, $3, $4, $5) RETURNING source_uuid",
        )
        .bind(at)
        .bind(name)
        .bind(kind)
        .bind(rel_root)
        .bind(memory_base)
        .fetch_one(self.handle.pool())
        .await?)
    }

    async fn former_root_sources(&self, root: &str) -> anyhow::Result<Vec<Uuid>> {
        Ok(sqlx::query_scalar(
            "SELECT s.source_uuid FROM projects.location_former_roots f
               JOIN memory.knowledge_sources s ON s.location_uuid = f.location_uuid
              WHERE f.root_path = $1 ORDER BY s.name COLLATE \"C\"",
        )
        .bind(root)
        .fetch_all(self.handle.pool())
        .await?)
    }
}

#[tokio::test]
async fn register_with_null_root_keeps_uuid_for_existing_and_new_source() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let old = fx.root("old");
    let at = fx.place("null-root", &old).await?;
    let existing = fx
        .insert_null_root(at, "skills", "checkout", Some(".claude/skills"), None)
        .await?;

    let skills = format!("{old}/.claude/skills");
    let memory = fx.memory(&old);
    let first = fx
        .register(at, &[("skills", skills.clone()), ("claude-memory", memory)])
        .await?;

    assert_eq!(first[0], existing);
    assert_ne!(first[1], existing);
    assert_eq!(
        kind_of(&fx.handle, first[0]).await?,
        kind("checkout", Some(".claude/skills"), None)
    );
    assert_eq!(
        kind_of(&fx.handle, first[1]).await?,
        kind("claude_memory", None, Some(CLAUDE_PROJECTS))
    );
    assert_eq!(
        effective_root(&fx.handle, first[0]).await?.as_deref(),
        Some(skills.as_str())
    );
    assert_eq!(
        effective_root(&fx.handle, first[1]).await?.as_deref(),
        Some(fx.memory(&old).as_str())
    );

    fx.handle.move_location(at, &fx.root("new")).await?;
    let new = fx.root("new");
    let again = fx
        .register(
            at,
            &[
                ("skills", format!("{new}/.claude/skills")),
                ("claude-memory", fx.memory(&new)),
            ],
        )
        .await?;
    assert_eq!(again, first);
    assert_eq!(
        effective_root(&fx.handle, again[0]).await?.as_deref(),
        Some(format!("{new}/.claude/skills").as_str())
    );
    assert_eq!(
        effective_root(&fx.handle, again[1]).await?.as_deref(),
        Some(fx.memory(&new).as_str())
    );
    assert_eq!(
        fx.stored_root(again[0]).await?,
        effective_root(&fx.handle, again[0]).await?
    );
    Ok(())
}

#[tokio::test]
async fn moving_checkout_with_nested_location_keeps_both_uuids_and_old_roots_resolve()
-> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let (outer_old, nested_old) = (fx.root("co"), fx.root("co/nested"));
    let outer = fx.place("outer", &outer_old).await?;
    let nested = fx.place("nested", &nested_old).await?;
    let outer_sources = fx
        .register(
            outer,
            &[
                ("claude-memory", fx.memory(&outer_old)),
                ("skills", format!("{outer_old}/.claude/skills")),
            ],
        )
        .await?;
    let nested_sources = fx
        .register(
            nested,
            &[
                ("claude-memory", fx.memory(&nested_old)),
                ("instructions", nested_old.clone()),
            ],
        )
        .await?;

    let moved = fx.handle.move_location(outer, &fx.root("moved")).await?;
    assert_eq!(moved.moved.len(), 2);

    let (outer_new, nested_new) = (fx.root("moved"), fx.root("moved/nested"));
    assert_eq!(
        fx.source_of(outer, "claude-memory").await?,
        outer_sources[0]
    );
    assert_eq!(fx.source_of(outer, "skills").await?, outer_sources[1]);
    assert_eq!(
        fx.source_of(nested, "claude-memory").await?,
        nested_sources[0]
    );
    assert_eq!(
        fx.source_of(nested, "instructions").await?,
        nested_sources[1]
    );
    let roots = [
        (outer_sources[0], fx.memory(&outer_new)),
        (outer_sources[1], format!("{outer_new}/.claude/skills")),
        (nested_sources[0], fx.memory(&nested_new)),
        (nested_sources[1], nested_new.clone()),
    ];
    for (source, root) in &roots {
        assert_eq!(
            effective_root(&fx.handle, *source).await?.as_deref(),
            Some(root.as_str()),
            "{source}"
        );
    }

    assert_eq!(fx.former_root_sources(&outer_old).await?, outer_sources);
    assert_eq!(fx.former_root_sources(&nested_old).await?, nested_sources);
    Ok(())
}

#[tokio::test]
async fn knowledge_root_fill_trigger_fills_null_root_for_stage_a_readers() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let root = fx.root("app");
    let at = fx.place("fill", &root).await?;
    let checkout = fx
        .insert_null_root(at, "skills", "checkout", Some(".claude/skills"), None)
        .await?;
    let whole = fx
        .insert_null_root(at, "instructions", "checkout", Some(""), None)
        .await?;
    let memory = fx
        .insert_null_root(
            at,
            "claude-memory",
            "claude_memory",
            None,
            Some(CLAUDE_PROJECTS),
        )
        .await?;
    let outside: Uuid = sqlx::query_scalar(
        "INSERT INTO memory.knowledge_sources(location_uuid, name, root_path)
         VALUES ($1, 'notes', $2) RETURNING source_uuid",
    )
    .bind(at)
    .bind("/elsewhere/notes")
    .fetch_one(fx.handle.pool())
    .await?;

    assert_eq!(
        fx.stored_root(checkout).await?,
        Some(format!("{root}/.claude/skills"))
    );
    assert_eq!(fx.stored_root(whole).await?, Some(root.clone()));
    assert_eq!(fx.stored_root(memory).await?, Some(fx.memory(&root)));
    assert_eq!(
        fx.stored_root(outside).await?.as_deref(),
        Some("/elsewhere/notes")
    );
    assert_eq!(
        kind_of(&fx.handle, outside).await?,
        kind("absolute", None, None)
    );
    Ok(())
}
