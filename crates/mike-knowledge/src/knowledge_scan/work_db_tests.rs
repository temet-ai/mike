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
    load(&db, ex, project, other.path(), home.path()).await?;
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

async fn load(
    db: &PersistHandle,
    ex: Executor,
    project: i64,
    other: &Path,
    home: &Path,
) -> anyhow::Result<()> {
    let mut count = 0_i64;
    for end in [10_i64, 100] {
        sqlx::query(
            "INSERT INTO projects.locations(machine_uuid,project_id,root_path)
           SELECT $1,$2,'/inactive/'||n FROM generate_series($3::bigint,$4::bigint) n",
        )
        .bind(ex.machine)
        .bind(project)
        .bind(count + 1)
        .bind(end)
        .execute(db.pool())
        .await?;
        sqlx::query(
            "UPDATE state.knowledge_work SET due_at=now()+interval '1 hour',processed=pending
          WHERE machine_uuid=$1",
        )
        .bind(ex.machine)
        .execute(db.pool())
        .await?;
        let active: i64 = sqlx::query_scalar(
            "SELECT w.id FROM state.knowledge_work w
            JOIN projects.locations l USING(location_uuid)
            WHERE w.machine_uuid=$1 AND w.purpose='collect' AND l.root_path=$2",
        )
        .bind(ex.machine)
        .bind(other.to_string_lossy().as_ref())
        .fetch_one(db.pool())
        .await?;
        let file = other.join("AGENTS.md");
        let body = format!("load fixture {end}");
        write(&file, &body)?;
        notify(db, ex, active, &file).await?;
        let job = only(db, ex, active).await?;
        let out = execute::run(db, home, &job).await?;
        assert_eq!((out.updated, out.bytes), (1, body.len() as i64));
        verify_recovery(db, ex).await?;
        count = end;
    }
    Ok(())
}

async fn verify_recovery(db: &PersistHandle, ex: Executor) -> anyhow::Result<()> {
    let mut boot = executor(db, ex.machine).await?;
    let mut more = true;
    let mut visited = std::collections::HashSet::new();
    while more {
        more = work::resume(db, boot).await?;
        if more && visited.is_empty() {
            boot = executor(db, ex.machine).await?;
        }
        let page = claim_page(db, boot, &mut visited).await?;
        assert!(page <= 32);
    }
    let expected: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM state.knowledge_work WHERE machine_uuid=$1 AND NOT retired",
    )
    .bind(ex.machine)
    .fetch_one(db.pool())
    .await?;
    assert_eq!(visited.len() as i64, expected);
    sqlx::query("UPDATE state.knowledge_work SET expires_at=NULL WHERE machine_uuid=$1")
        .bind(ex.machine)
        .execute(db.pool())
        .await?;
    Ok(())
}

async fn claim_page(
    db: &PersistHandle,
    boot: Executor,
    visited: &mut std::collections::HashSet<i64>,
) -> anyhow::Result<usize> {
    let mut page = 0;
    loop {
        let jobs = work::claim(db, boot, super::SLOTS as i64).await?;
        assert!(jobs.len() <= super::SLOTS);
        if jobs.is_empty() {
            break;
        }
        for job in jobs {
            assert!(visited.insert(job.id));
            page += 1;
        }
    }
    Ok(page)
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
