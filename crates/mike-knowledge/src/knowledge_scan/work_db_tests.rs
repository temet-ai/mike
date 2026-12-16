use super::{
    execute,
    scan_test_support::{ScanMemo, durable_tempdir, executor, register, scan_machine, write},
};
use crate::scoped_work::Executor;
use crate::store::persistence::{
    PersistHandle,
    knowledge_repo::KnowledgePersist,
    knowledge_work as work,
    project_knowledge::{KnowledgeQuery, ScanInput},
    test_support::{acquire_ephemeral_db, seed_project},
};
use serde_json::json;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const PROJECT: &str = "/test/knowledge-work";

async fn search(db: &PersistHandle, word: &str) -> anyhow::Result<Vec<String>> {
    let hit = db
        .knowledge()
        .search_project_knowledge(&KnowledgeQuery {
            project: PROJECT.into(),
            query: word.into(),
            ..KnowledgeQuery::default()
        })
        .await?;
    Ok(hit["items"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("missing hits"))?
        .iter()
        .filter_map(|r| r["path"].as_str().map(String::from))
        .collect())
}

async fn notify(db: &PersistHandle, ex: Executor, id: i64, path: &Path) -> anyhow::Result<()> {
    work::enqueue(
        db,
        ex.machine,
        json!([{"id":id,"reason":"filesystem","paths":[path]}]),
    )
    .await?;
    Ok(())
}

async fn only(db: &PersistHandle, ex: Executor, id: i64) -> anyhow::Result<work::Claim> {
    let mut jobs = work::claim(db, ex, 4).await?;
    assert_eq!(jobs.len(), 1);
    let job = jobs.remove(0);
    assert_eq!(job.id, id);
    Ok(job)
}

#[tokio::test]
async fn changed_source_publishes_search_while_missing_peer_backs_off() -> anyhow::Result<()> {
    let fixture = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("test DB required"))?;
    let db = fixture.persist().await?;
    let project = seed_project(db.pool(), PROJECT).await?;
    let root = durable_tempdir()?;
    let other = durable_tempdir()?;
    let home = durable_tempdir()?;
    let machine = Uuid::new_v4();
    let loc = register(&db, PROJECT, machine, root.path()).await?;
    register(&db, PROJECT, machine, other.path()).await?;
    register(&db, PROJECT, Uuid::new_v4(), root.path()).await?;
    let config = root.path().join(".mike/knowledge.json");
    write(
        &config,
        r#"{"sources":[{"name":"notes","path":"docs"},{"name":"missing","path":"offline"}]}"#,
    )?;
    let file = root.path().join("docs/one.md");
    write(&file, "old text")?;
    write(&root.path().join("docs/two.md"), "unchanged")?;
    write(&other.path().join("AGENTS.md"), "different location")?;
    let initial = scan_machine(&db, machine, home.path(), &mut ScanMemo::default()).await?;
    assert_eq!(initial.failed, 1);
    embedding_limit(&db).await?;
    let ex = executor(&db, machine).await?;
    let (id,source):(i64,Uuid)=sqlx::query_as("SELECT w.id,w.source_uuid FROM state.knowledge_work w
        JOIN memory.knowledge_sources s USING(source_uuid) WHERE w.location_uuid=$1 AND s.name='notes'")
        .bind(loc).fetch_one(db.pool()).await?;
    let changed = "porcupine habitat";
    write(&file, changed)?;
    notify(&db, ex, id, &file).await?;
    let job = only(&db, ex, id).await?;
    assert!(work::claim(&db, ex, 1).await?.is_empty());
    notify(&db, ex, id, &file).await?;
    let out = execute::run(&db, home.path(), &job).await?;
    assert_eq!((out.bytes, out.updated), (changed.len() as i64, 1));
    assert!(job.defer(&db, "stale").await.is_err());
    let newer = only(&db, ex, id).await?;
    assert!(newer.pending > job.pending && !newer.dirty.is_empty());
    assert_eq!(execute::run(&db, home.path(), &newer).await?.updated, 0);
    assert_eq!(search(&db, "porcupine").await?, ["one.md"]);
    let moved = root.path().join("docs/renamed.md");
    std::fs::rename(&file, &moved)?;
    notify(&db, ex, id, &file).await?;
    notify(&db, ex, id, &moved).await?;
    execute::run(&db, home.path(), &only(&db, ex, id).await?).await?;
    assert_eq!(search(&db, "porcupine").await?, ["renamed.md"]);
    std::fs::remove_file(&moved)?;
    sqlx::query("UPDATE state.knowledge_work SET due_at=now() WHERE id=$1")
        .bind(id)
        .execute(db.pool())
        .await?;
    let expired = only(&db, ex, id).await?;
    sqlx::query("UPDATE state.knowledge_work SET due_at=now(),expires_at=now() WHERE id=$1")
        .bind(id)
        .execute(db.pool())
        .await?;
    let resumed = only(&db, ex, id).await?;
    assert!(expired.defer(&db, "late").await.is_err());
    assert_eq!(execute::run(&db, home.path(), &resumed).await?.updated, 1);
    assert!(search(&db, "porcupine").await?.is_empty());
    verify_missing_folder(&db, ex, loc, root.path(), home.path()).await?;
    verify_retirement(&db, ex, source, &config, home.path()).await?;
    verify_absence(&db, ex, loc, root.path(), home.path()).await?;
    super::recovery_db_tests::load(&db, project, home.path()).await?;
    fixture.cleanup().await
}

#[derive(sqlx::FromRow, Debug, PartialEq)]
struct Waiting {
    waits: bool,
    fence: i64,
    failure: Option<String>,
    failed_at: Option<String>,
}

impl Waiting {
    async fn of(db: &PersistHandle, id: i64) -> anyhow::Result<Self> {
        Ok(sqlx::query_as(
            "SELECT w.due_at='infinity' AND w.attempts=0 AND w.expires_at IS NULL
                    AND w.last_error IS NULL AND NOT w.retired AS waits,
                w.fence, s.last_failure AS failure, s.last_failure_at::text AS failed_at
            FROM state.knowledge_work w JOIN memory.knowledge_sources s USING(source_uuid)
            WHERE w.id=$1",
        )
        .bind(id)
        .fetch_one(db.pool())
        .await?)
    }
}

async fn work_id(db: &PersistHandle, location: Uuid, source: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT w.id FROM state.knowledge_work w JOIN memory.knowledge_sources s USING(source_uuid)
        WHERE w.location_uuid=$1 AND s.name=$2",
    )
    .bind(location)
    .bind(source)
    .fetch_one(db.pool())
    .await?)
}

async fn live_files(db: &PersistHandle, id: i64) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT d.relative_path FROM state.knowledge_work w
        JOIN memory.knowledge_documents d USING(source_uuid)
        WHERE w.id=$1 AND d.deleted_at IS NULL",
    )
    .bind(id)
    .fetch_all(db.pool())
    .await?)
}

struct MissingFolder<'a> {
    db: &'a PersistHandle,
    home: &'a Path,
    root: &'a Path,
    config: PathBuf,
    id: i64,
    catalog: i64,
}

async fn verify_missing_folder(
    db: &PersistHandle,
    ex: Executor,
    location: Uuid,
    root: &Path,
    home: &Path,
) -> anyhow::Result<()> {
    let catalog = sqlx::query_scalar(
        "SELECT id FROM state.knowledge_work WHERE location_uuid=$1 AND purpose='catalog'",
    )
    .bind(location)
    .fetch_one(db.pool())
    .await?;
    let missing = MissingFolder {
        db,
        home,
        root,
        config: root.join(".mike/knowledge.json"),
        id: work_id(db, location, "missing").await?,
        catalog,
    };
    let parked = Waiting::of(db, missing.id).await?;
    assert!(parked.waits);
    let failure = parked.failure.as_deref().unwrap_or_default();
    assert!(failure.contains("does not exist"), "{failure}");
    missing.hints_and_catalogs_leave_it(ex).await?;
    let restarted = missing.restart_leaves_it(ex).await?;
    assert_eq!(Waiting::of(db, missing.id).await?, parked);
    missing.repeat_records_nothing(restarted, parked).await?;
    missing.returned_folder_is_searchable(restarted).await
}

impl MissingFolder<'_> {
    async fn run_catalog(&self, ex: Executor) -> anyhow::Result<()> {
        notify(self.db, ex, self.catalog, &self.config).await?;
        let job = only(self.db, ex, self.catalog).await?;
        assert_eq!(execute::run(self.db, self.home, &job).await?.failed, 0);
        Ok(())
    }

    async fn hints_and_catalogs_leave_it(&self, ex: Executor) -> anyhow::Result<()> {
        let overflow = json!([{"id":self.id,"reason":"overflow","paths":[]}]);
        work::enqueue(self.db, ex.machine, overflow).await?;
        notify(self.db, ex, self.id, self.root).await?;
        assert!(work::claim(self.db, ex, 4).await?.is_empty());
        self.run_catalog(ex).await?;
        assert!(work::claim(self.db, ex, 4).await?.is_empty());
        Ok(())
    }

    async fn restart_leaves_it(&self, ex: Executor) -> anyhow::Result<Executor> {
        let restarted = executor(self.db, ex.machine).await?;
        work::resume(self.db, restarted).await?;
        let resumed = work::claim(self.db, restarted, 32).await?;
        assert!(resumed.iter().any(|job| job.id == self.catalog));
        for job in resumed {
            assert_eq!(execute::run(self.db, self.home, &job).await?.failed, 0);
        }
        assert!(work::claim(self.db, restarted, 4).await?.is_empty());
        Ok(restarted)
    }

    async fn repeat_records_nothing(&self, ex: Executor, parked: Waiting) -> anyhow::Result<()> {
        sqlx::query("UPDATE state.knowledge_work SET due_at=now() WHERE id=$1")
            .bind(self.id)
            .execute(self.db.pool())
            .await?;
        let repeated = only(self.db, ex, self.id).await?;
        assert_eq!(execute::run(self.db, self.home, &repeated).await?.failed, 0);
        let expected = Waiting {
            fence: parked.fence + 1,
            ..parked
        };
        assert_eq!(Waiting::of(self.db, self.id).await?, expected);
        Ok(())
    }

    async fn returned_folder_is_searchable(&self, ex: Executor) -> anyhow::Result<()> {
        write(&self.root.join("offline/found.md"), "hedgehog habitat")?;
        self.run_catalog(ex).await?;
        let returned = only(self.db, ex, self.id).await?;
        assert_eq!(returned.reason, "root_returned");
        assert_eq!(
            execute::run(self.db, self.home, &returned).await?.updated,
            1
        );
        assert_eq!(search(self.db, "hedgehog").await?, ["found.md"]);
        Ok(())
    }
}

async fn verify_retirement(
    db: &PersistHandle,
    ex: Executor,
    source: Uuid,
    config: &Path,
    home: &Path,
) -> anyhow::Result<()> {
    let (catalog, id): (i64, i64) = sqlx::query_as(
        "SELECT c.id,w.id FROM state.knowledge_work c JOIN state.knowledge_work w
        ON c.location_uuid=w.location_uuid WHERE c.purpose='catalog' AND w.source_uuid=$1",
    )
    .bind(source)
    .fetch_one(db.pool())
    .await?;
    restore_search_hit(db, ex, id, config, home).await?;
    write(config, "{")?;
    notify(db, ex, catalog, config).await?;
    assert_eq!(
        execute::run(db, home, &only(db, ex, catalog).await?)
            .await?
            .failed,
        1
    );
    assert_eq!(search(db, "porcupine").await?, ["two.md"]);
    write(config, "{}")?;
    notify(db, ex, catalog, config).await?;
    execute::run(db, home, &only(db, ex, catalog).await?).await?;
    assert!(search(db, "porcupine").await?.is_empty());
    reject_retired_scan(db, source).await
}

async fn restore_search_hit(
    db: &PersistHandle,
    ex: Executor,
    id: i64,
    config: &Path,
    home: &Path,
) -> anyhow::Result<()> {
    let file = config
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| anyhow::anyhow!("root"))?
        .join("docs/two.md");
    write(&file, "porcupine recovery")?;
    notify(db, ex, id, &file).await?;
    execute::run(db, home, &only(db, ex, id).await?).await?;
    Ok(())
}

async fn reject_retired_scan(db: &PersistHandle, source: Uuid) -> anyhow::Result<()> {
    let generation =
        sqlx::query_scalar("SELECT generation FROM memory.knowledge_sources WHERE source_uuid=$1")
            .bind(source)
            .fetch_one(db.pool())
            .await?;
    let error = db
        .knowledge()
        .ingest_knowledge_scan(
            source,
            &ScanInput {
                generation,
                documents: vec![],
            },
        )
        .await
        .err()
        .ok_or_else(|| anyhow::anyhow!("retired source accepted an external scan"))?;
    assert!(error.to_string().contains("retired"));
    Ok(())
}

async fn embedding_limit(db: &PersistHandle) -> anyhow::Result<()> {
    use crate::embed_worker::{
        knowledge::sweep, knowledge_settings::KnowledgeSweepSettings, knowledge_tests::breaker,
    };
    let mock = crate::api::embedding_test_server::serve().await?;
    let settings = KnowledgeSweepSettings::load(db).await;
    let report = sweep(db, &mock.service, &mut breaker())
        .await?
        .ok_or_else(|| anyhow::anyhow!("mock worker unavailable"))?;
    assert!(report.embedded > settings.concurrency);
    assert_eq!(
        mock.peak.load(std::sync::atomic::Ordering::SeqCst),
        settings.concurrency
    );
    Ok(())
}

async fn index_instructions(
    db: &PersistHandle,
    ex: Executor,
    location: Uuid,
    root: &Path,
    home: &Path,
) -> anyhow::Result<i64> {
    let id = work_id(db, location, "instructions").await?;
    let file = root.join("AGENTS.md");
    write(&file, "kept while the checkout is away")?;
    notify(db, ex, id, &file).await?;
    let out = execute::run(db, home, &only(db, ex, id).await?).await?;
    assert_eq!(out.updated, 1);
    Ok(id)
}

async fn run_instructions(
    db: &PersistHandle,
    home: &Path,
    jobs: &[work::Claim],
    id: i64,
    (failed, waits): (usize, bool),
) -> anyhow::Result<()> {
    let job = jobs
        .iter()
        .find(|j| j.id == id)
        .ok_or_else(|| anyhow::anyhow!("instructions are not due"))?;
    assert_eq!(execute::run(db, home, job).await?.failed, failed);
    assert_eq!(Waiting::of(db, id).await?.waits, waits);
    assert_eq!(live_files(db, id).await?, ["AGENTS.md"]);
    Ok(())
}

async fn run_waiting_catalog(
    db: &PersistHandle,
    home: &Path,
    job: &work::Claim,
) -> anyhow::Result<()> {
    assert_eq!(execute::run(db, home, job).await?.failed, 0);
    let waiting: bool = sqlx::query_scalar(
        "SELECT pending>processed AND due_at='infinity' AND expires_at IS NULL
            AND last_error IS NULL AND attempts=0 FROM state.knowledge_work WHERE id=$1",
    )
    .bind(job.id)
    .fetch_one(db.pool())
    .await?;
    assert!(waiting);
    Ok(())
}

async fn verify_absence(
    db: &PersistHandle,
    ex: Executor,
    location: Uuid,
    root: &Path,
    home: &Path,
) -> anyhow::Result<()> {
    let instructions = index_instructions(db, ex, location, root, home).await?;
    let temporary = durable_tempdir()?;
    let moved = temporary.path().join("away");
    std::fs::rename(root, &moved)?;
    sqlx::query("UPDATE projects.locations SET gone_at=now() WHERE location_uuid=$1")
        .bind(location)
        .execute(db.pool())
        .await?;
    let jobs = work::claim(db, ex, 16).await?;
    run_instructions(db, home, &jobs, instructions, (1, true)).await?;
    let job = jobs
        .into_iter()
        .find(|j| j.location_uuid == Some(location) && j.purpose == "catalog")
        .ok_or_else(|| anyhow::anyhow!("missing catalog"))?;
    run_waiting_catalog(db, home, &job).await?;
    std::fs::rename(moved, root)?;
    sqlx::query("UPDATE projects.locations SET gone_at=NULL WHERE location_uuid=$1")
        .bind(location)
        .execute(db.pool())
        .await?;
    let jobs = work::claim(db, ex, 16).await?;
    run_instructions(db, home, &jobs, instructions, (0, false)).await?;
    let revived = jobs
        .into_iter()
        .find(|j| j.id == job.id)
        .ok_or_else(|| anyhow::anyhow!("catalog did not resume"))?;
    assert!(revived.pending > job.pending);
    assert!(job.wait_for_checkout(db).await.is_err());
    assert_eq!(execute::run(db, home, &revived).await?.failed, 0);
    Ok(())
}
