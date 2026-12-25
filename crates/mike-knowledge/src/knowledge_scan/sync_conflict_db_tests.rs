use super::files::{self, SourceKind};
use super::scan_test_support::{ScanMemo, durable_tempdir, register, scan_machine, write};
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::project_knowledge::{
    MachineSourceInput, RegisteredSource, ScanInput, SourceInput, SourceOwner,
};
use crate::store::persistence::{
    PersistHandle,
    test_support::{TestDb, seed_project},
};
use std::path::Path;
use uuid::Uuid;

type ExternalDocument = (String, i64, String, String, bool);

struct External {
    owner: SourceOwner,
    name: &'static str,
    root: String,
    source: RegisteredSource,
}

impl External {
    async fn register(
        db: &PersistHandle,
        owner: SourceOwner,
        name: &'static str,
        root: &Path,
    ) -> anyhow::Result<Self> {
        let root = root.to_string_lossy().into_owned();
        let rows = match owner {
            SourceOwner::Location(location_uuid) => {
                db.knowledge()
                    .register_knowledge_sources(&[SourceInput {
                        location_uuid,
                        name: name.into(),
                        root_path: root.clone(),
                    }])
                    .await?
            }
            SourceOwner::Machine(machine_uuid) => {
                db.knowledge()
                    .register_machine_knowledge_sources(&[MachineSourceInput {
                        machine_uuid,
                        name: name.into(),
                        root_path: root.clone(),
                    }])
                    .await?
            }
        };
        let source = rows
            .into_iter()
            .next()
            .flatten()
            .ok_or_else(|| anyhow::anyhow!("failed external registration"))?;
        Ok(Self {
            owner,
            name,
            root,
            source,
        })
    }

    async fn ingest(&self, db: &PersistHandle, body: &str, offset: i64) -> anyhow::Result<()> {
        let root = Path::new(&self.root);
        let file = root.join("original.md");
        write(&file, body)?;
        let input = ScanInput {
            generation: self.source.generation + offset,
            documents: vec![files::read_document(root, &file, SourceKind::Tree, None)?],
        };
        let result = db
            .knowledge()
            .ingest_knowledge_scan(self.source.source_uuid, &input)
            .await?;
        assert_eq!(result["revisions_written"], 1);
        Ok(())
    }

    async fn conflict(&self, db: &PersistHandle) -> anyhow::Result<()> {
        let error:String=sqlx::query_scalar("SELECT last_error FROM state.knowledge_work
            WHERE purpose='catalog' AND (location_uuid=$1 OR (location_uuid IS NULL AND machine_uuid=$1))")
            .bind(self.owner.uuid()).fetch_one(db.pool()).await?;
        assert_eq!(
            error,
            format!(
                "source registration conflict for {}: external owns {} at {}",
                self.owner, self.name, self.root
            )
        );
        self.preserved(db, "original body", 1).await
    }

    async fn preserved(&self, db: &PersistHandle, body: &str, offset: i64) -> anyhow::Result<()> {
        let stored = db
            .knowledge()
            .stored_source_root(self.owner, self.name)
            .await?;
        assert_eq!(stored.as_deref(), Some(self.root.as_str()));
        let rows: Vec<ExternalDocument> = sqlx::query_as(
            "SELECT s.collector,s.generation,d.relative_path,r.body,w.id IS NULL
             FROM memory.knowledge_sources s
             JOIN memory.knowledge_documents d USING(source_uuid)
             JOIN memory.knowledge_revisions r ON r.id=d.current_revision
             LEFT JOIN state.knowledge_work w ON w.source_uuid=s.source_uuid
             WHERE s.source_uuid=$1 AND d.deleted_at IS NULL",
        )
        .bind(self.source.source_uuid)
        .fetch_all(db.pool())
        .await?;
        assert_eq!(
            rows,
            vec![(
                "external".into(),
                self.source.generation + offset,
                "original.md".into(),
                body.into(),
                true
            )]
        );
        Ok(())
    }
}

#[tokio::test]
async fn catalog_conflicts_preserve_external_sources_through_declaration_removal()
-> anyhow::Result<()> {
    let test_db = TestDb::bootstrap()
        .await?
        .ok_or_else(|| anyhow::anyhow!("test database required"))?;
    let fixture = test_db.acquire_shared().await?;
    let db = fixture.persist().await?;
    let machine = Uuid::new_v4();
    let project = format!("/test/scan-conflict-{machine}");
    seed_project(db.pool(), &project).await?;
    let checkout = durable_tempdir()?;
    let home = durable_tempdir()?;
    let loc = register(&db, &project, machine, checkout.path()).await?;
    let local = External::register(
        &db,
        SourceOwner::Location(loc),
        "notes",
        &checkout.path().join("external"),
    )
    .await?;
    let global = External::register(
        &db,
        SourceOwner::Machine(machine),
        "skills",
        &home.path().join("skills"),
    )
    .await?;
    for source in [&local, &global] {
        source.ingest(&db, "original body", 0).await?;
    }
    verify_catalog(&db, machine, checkout.path(), home.path(), &local, &global).await
}

async fn verify_catalog(
    db: &PersistHandle,
    machine: Uuid,
    root: &Path,
    home: &Path,
    local: &External,
    global: &External,
) -> anyhow::Result<()> {
    let config = root.join(".mike/knowledge.json");
    write(&root.join("docs/replacement.md"), "catalog body")?;
    write(&root.join("AGENTS.md"), "unrelated managed instruction")?;
    let mut memo = ScanMemo::default();
    for path in ["docs", "external"] {
        write(
            &config,
            &serde_json::json!({"sources":[{"name":"notes","path":path}]}).to_string(),
        )?;
        let out = scan_machine(db, machine, home, &mut memo).await?;
        assert_eq!((out.failed, out.scanned), (2, 1));
        local.conflict(db).await?;
        global.conflict(db).await?;
    }
    write(&config, "{}")?;
    assert_eq!(scan_machine(db, machine, home, &mut memo).await?.failed, 1);
    for source in [local, global] {
        source.preserved(db, "original body", 1).await?;
        source.ingest(db, "subsequent external edit", 1).await?;
        source.preserved(db, "subsequent external edit", 2).await?;
    }
    Ok(())
}
