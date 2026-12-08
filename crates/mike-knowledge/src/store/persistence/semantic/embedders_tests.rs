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

async fn insert(persist: &PersistHandle, key: &str) -> anyhow::Result<i64> {
    Ok(persist
        .knowledge()
        .insert_semantic_embedder(&NewEmbedder {
            embedder_key: key,
            model: "nomic-embed-text-v1.5",
            dim: 768,
            chunk_max_chars: 1024,
            prefix_version: "doc-prefix-v1",
            url: "http://127.0.0.1:11434/v1",
            canary_version: "test",
            canary_vectors: serde_json::json!({}),
            first_seen_at: chrono::Utc::now(),
        })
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
    let persist = PersistHandle::connect(&db.database_url).await?;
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
    let persist = PersistHandle::connect(&db.database_url).await?;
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
    let persist = PersistHandle::connect(&db.database_url).await?;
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
    let persist = PersistHandle::connect(&db.database_url).await?;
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
