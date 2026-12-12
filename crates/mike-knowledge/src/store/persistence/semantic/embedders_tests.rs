use serde::Deserialize;
use sqlx::PgPool;
use sqlx::postgres::PgListener;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::NewEmbedder;
use crate::change_feed::{ChangeFeed, spawn_change_feed_for_tests};
use crate::store::models::{ProxyEvent, RowChangedTable};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::test_support::acquire_ephemeral_db;

struct Fed {
    feed: ChangeFeed,
    shutdown: CancellationToken,
    _events: broadcast::Sender<ProxyEvent>,
}

impl Drop for Fed {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

fn fed(persist: &PersistHandle) -> Fed {
    let feed = ChangeFeed::new();
    let (events, rx) = broadcast::channel(16);
    let shutdown = CancellationToken::new();
    spawn_change_feed_for_tests(
        &feed,
        Some(persist),
        rx,
        shutdown.clone(),
        &TaskTracker::new(),
    );
    Fed {
        feed,
        shutdown,
        _events: events,
    }
}

fn embedder(key: &str) -> NewEmbedder<'_> {
    NewEmbedder {
        embedder_key: key,
        model: "nomic-embed-text-v1.5",
        dim: 768,
        chunk_max_chars: 1024,
        prefix_version: "doc-prefix-v1",
        url: "http://127.0.0.1:11434/v1",
        canary_version: "test",
        canary_vectors: serde_json::json!({}),
        first_seen_at: chrono::Utc::now(),
    }
}

async fn insert(persist: &PersistHandle, key: &str) -> anyhow::Result<i64> {
    Ok(persist
        .knowledge()
        .insert_semantic_embedder(&embedder(key))
        .await?)
}

async fn retire_behind_the_memo(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query("UPDATE memory.semantic_embedders SET status = 'retired' WHERE status = 'current'")
        .execute(pool)
        .await?;
    Ok(())
}

async fn current_key(persist: &PersistHandle) -> anyhow::Result<Option<String>> {
    Ok(persist
        .knowledge()
        .current_semantic_embedder()
        .await?
        .map(|row| row.embedder_key))
}

#[tokio::test]
async fn current_embedder_with_a_fed_feed_reads_again_only_after_a_change() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = db.persist().await?;
    let fed = fed(&persist);
    let pool = PgPool::connect(&db.database_url).await?;
    insert(&persist, "memo-a").await?;
    assert_eq!(current_key(&persist).await?.as_deref(), Some("memo-a"));
    retire_behind_the_memo(&pool).await?;
    assert_eq!(
        current_key(&persist).await?.as_deref(),
        Some("memo-a"),
        "a read with no change in between went to the database again"
    );
    fed.feed.record(RowChangedTable::Requests, None);
    assert_eq!(current_key(&persist).await?.as_deref(), Some("memo-a"));
    fed.feed.record(RowChangedTable::SemanticEmbedders, None);
    assert_eq!(
        current_key(&persist).await?,
        None,
        "a semantic_embedders notice did not make the next read fresh"
    );
    insert(&persist, "memo-b").await?;
    assert_eq!(
        current_key(&persist).await?.as_deref(),
        Some("memo-b"),
        "the writer's own insert did not make the next read fresh"
    );
    pool.close().await;
    db.cleanup().await
}

#[tokio::test]
async fn current_embedder_after_touch_shows_the_new_check_time() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = db.persist().await?;
    let _fed = fed(&persist);
    let id = insert(&persist, "memo-touch").await?;
    let Some(before) = persist.knowledge().current_semantic_embedder().await? else {
        anyhow::bail!("no current embedder after insert");
    };
    persist
        .knowledge()
        .touch_semantic_embedder(id, "http://10.0.0.9:11434/v1")
        .await?;
    let Some(after) = persist.knowledge().current_semantic_embedder().await? else {
        anyhow::bail!("no current embedder after touch");
    };
    assert!(after.urls_seen.len() > before.urls_seen.len());
    db.cleanup().await
}

#[tokio::test]
async fn current_embedder_without_a_fed_feed_reads_the_database_each_time() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = db.persist().await?;
    let pool = PgPool::connect(&db.database_url).await?;
    insert(&persist, "unfed").await?;
    assert_eq!(current_key(&persist).await?.as_deref(), Some("unfed"));
    retire_behind_the_memo(&pool).await?;
    assert_eq!(current_key(&persist).await?, None);
    pool.close().await;
    db.cleanup().await
}

#[derive(Debug, Deserialize)]
struct RowChanged {
    table: RowChangedTable,
}

#[tokio::test]
async fn semantic_embedder_write_sends_a_row_changed_notice() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = db.persist().await?;
    let mut listener = PgListener::connect(&db.database_url).await?;
    listener.listen("proxy.row_changed").await?;
    insert(&persist, "notice").await?;
    loop {
        let notice = listener.recv().await?;
        let changed: RowChanged = serde_json::from_str(notice.payload())?;
        if changed.table == RowChangedTable::SemanticEmbedders {
            break;
        }
    }
    db.cleanup().await
}

#[tokio::test]
async fn replace_embedder_with_stale_expected_id_preserves_the_winner() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let observer = db.persist().await?;
    let adopter = db.persist().await?;
    let before = insert(&observer, "before").await?;
    let winner = insert(&adopter, "winner").await?;
    let replaced = observer
        .knowledge()
        .replace_semantic_embedder(&embedder("stale-observer"), Some(before))
        .await?;
    assert_eq!(replaced, None);
    let rows = adopter.knowledge().list_semantic_embedders().await?;
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|row| row.id == winner && row.status == "current")
    );
    assert!(
        rows.iter()
            .any(|row| row.id == before && row.status == "retired")
    );
    db.cleanup().await
}

#[tokio::test]
async fn replace_embedder_with_no_expected_record_succeeds_only_once() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let first = db.persist().await?;
    let second = db.persist().await?;
    let Some(winner) = first
        .knowledge()
        .replace_semantic_embedder(&embedder("first"), None)
        .await?
    else {
        anyhow::bail!("empty registry refused its first record");
    };
    assert_eq!(
        second
            .knowledge()
            .replace_semantic_embedder(&embedder("second"), None)
            .await?,
        None
    );
    let rows = second.knowledge().list_semantic_embedders().await?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, winner);
    assert_eq!(rows[0].status, "current");
    db.cleanup().await
}

#[tokio::test]
async fn replace_embedder_with_current_id_replaces_and_allows_explicit_adoption()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let observer = db.persist().await?;
    let adopter = db.persist().await?;
    let before = insert(&observer, "before").await?;
    let Some(replacement) = observer
        .knowledge()
        .replace_semantic_embedder(&embedder("replacement"), Some(before))
        .await?
    else {
        anyhow::bail!("current record refused replacement");
    };
    let explicit = insert(&adopter, "explicit").await?;
    let rows = observer.knowledge().list_semantic_embedders().await?;
    assert_eq!(rows.len(), 3);
    assert!(
        rows.iter()
            .any(|row| row.id == explicit && row.status == "current")
    );
    assert!(
        rows.iter()
            .any(|row| row.id == replacement && row.status == "retired")
    );
    assert!(
        rows.iter()
            .any(|row| row.id == before && row.status == "retired")
    );
    db.cleanup().await
}

#[tokio::test]
async fn replace_embedder_with_invalid_record_keeps_the_current_record() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let before = insert(&persist, "before").await?;
    let mut invalid = embedder("invalid");
    invalid.dim = -1;
    assert!(
        persist
            .knowledge()
            .replace_semantic_embedder(&invalid, Some(before))
            .await
            .is_err()
    );
    let rows = persist.knowledge().list_semantic_embedders().await?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, before);
    assert_eq!(rows[0].status, "current");
    db.cleanup().await
}

async fn wait_for_registry_writer(pool: &PgPool) -> anyhow::Result<()> {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let waiting = sqlx::query_scalar!(
                r#"SELECT EXISTS (
                       SELECT 1 FROM pg_locks l
                       JOIN pg_database d ON d.oid = l.database
                       WHERE d.datname = current_database()
                         AND l.relation = 'memory.semantic_embedders'::regclass
                         AND NOT l.granted
                   ) AS "waiting!""#
            )
            .fetch_one(pool)
            .await?;
            if waiting {
                return anyhow::Ok(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await?
}

#[tokio::test]
async fn replace_embedder_waiting_for_adoption_rechecks_after_the_commit() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let adopter = db.persist().await?;
    let observer = db.persist().await?;
    let before = insert(&adopter, "before").await?;
    let mut adoption = super::lock_embedder_registry(adopter.pool()).await?;
    let winner = super::retire_and_insert_embedder(&mut adoption, &embedder("winner")).await?;
    let replacement = tokio::spawn(async move {
        observer
            .knowledge()
            .replace_semantic_embedder(&embedder("stale-observer"), Some(before))
            .await
    });
    wait_for_registry_writer(adopter.pool()).await?;
    adoption.commit().await?;
    assert_eq!(replacement.await??, None);
    let rows = adopter.knowledge().list_semantic_embedders().await?;
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|row| row.id == winner && row.status == "current")
    );
    assert!(
        rows.iter()
            .any(|row| row.id == before && row.status == "retired")
    );
    db.cleanup().await
}
