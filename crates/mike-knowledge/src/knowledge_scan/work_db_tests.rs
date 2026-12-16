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
use std::path::Path;
use uuid::Uuid;

const PROJECT: &str = "/test/knowledge-work";

async fn search(db: &PersistHandle) -> anyhow::Result<Vec<String>> {
    let hit = db
        .knowledge()
        .search_project_knowledge(&KnowledgeQuery {
            project: PROJECT.into(),
            query: "porcupine".into(),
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
    assert_eq!(search(&db).await?, ["one.md"]);
    let moved = root.path().join("docs/renamed.md");
    std::fs::rename(&file, &moved)?;
    notify(&db, ex, id, &file).await?;
    notify(&db, ex, id, &moved).await?;
    execute::run(&db, home.path(), &only(&db, ex, id).await?).await?;
    assert_eq!(search(&db).await?, ["renamed.md"]);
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
    assert!(search(&db).await?.is_empty());
    verify_retirement(&db, ex, source, &config, home.path()).await?;
    verify_absence(&db, ex, loc, root.path(), home.path()).await?;
    super::recovery_db_tests::load(&db, project, home.path()).await?;
    fixture.cleanup().await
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
    assert_eq!(search(db).await?, ["two.md"]);
    write(config, "{}")?;
    notify(db, ex, catalog, config).await?;
    execute::run(db, home, &only(db, ex, catalog).await?).await?;
    assert!(search(db).await?.is_empty());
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

async fn verify_absence(
    db: &PersistHandle,
    ex: Executor,
    location: Uuid,
    root: &Path,
    home: &Path,
) -> anyhow::Result<()> {
    let temporary = durable_tempdir()?;
    let moved = temporary.path().join("away");
    std::fs::rename(root, &moved)?;
    sqlx::query("UPDATE projects.locations SET gone_at=now() WHERE location_uuid=$1")
        .bind(location)
        .execute(db.pool())
        .await?;
    let job = work::claim(db, ex, 16)
        .await?
        .into_iter()
        .find(|j| j.location_uuid == Some(location) && j.purpose == "catalog")
        .ok_or_else(|| anyhow::anyhow!("missing catalog"))?;
    assert_eq!(execute::run(db, home, &job).await?.failed, 0);
    let waiting: bool = sqlx::query_scalar(
        "SELECT pending>processed AND due_at='infinity' AND expires_at IS NULL
            AND last_error IS NULL AND attempts=0 FROM state.knowledge_work WHERE id=$1",
    )
    .bind(job.id)
    .fetch_one(db.pool())
    .await?;
    assert!(waiting);
    std::fs::rename(moved, root)?;
    sqlx::query("UPDATE projects.locations SET gone_at=NULL WHERE location_uuid=$1")
        .bind(location)
        .execute(db.pool())
        .await?;
    let revived = work::claim(db, ex, 16)
        .await?
        .into_iter()
        .find(|j| j.id == job.id)
        .ok_or_else(|| anyhow::anyhow!("catalog did not resume"))?;
    assert!(revived.pending > job.pending);
    assert!(job.wait_for_checkout(db).await.is_err());
    assert_eq!(execute::run(db, home, &revived).await?.failed, 0);
    Ok(())
}
