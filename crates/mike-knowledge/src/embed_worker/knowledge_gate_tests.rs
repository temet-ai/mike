use chrono::{Duration as Span, Utc};
use serde::Deserialize;
use sqlx::PgPool;
use sqlx::postgres::PgListener;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::*;
use crate::change_feed::{ChangeFeed, spawn_change_feed_for_tests};
use crate::embed_worker::knowledge::{SweepUpkeep, lead_sweep};
use crate::embed_worker::knowledge_tests::{breaker, embedding_server};
use crate::store::persistence::test_support::acquire_ephemeral_db;

struct Fed {
    feed: ChangeFeed,
    shutdown: CancellationToken,
    _events: broadcast::Sender<crate::store::models::ProxyEvent>,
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

async fn kind(pool: &PgPool) -> anyhow::Result<String> {
    let kind = format!("gate_{}", uuid::Uuid::new_v4().simple());
    sqlx::query(
        "INSERT INTO memory.knowledge_kinds (kind, body_view, label)
         VALUES ($1, 'memory.no_such_gate_view', $1)",
    )
    .bind(&kind)
    .execute(pool)
    .await?;
    Ok(kind)
}

async fn waiting_item(
    pool: &PgPool,
    kind: &str,
    source_id: i64,
    wait: &str,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.knowledge_items (kind, source_id, needs_embedding, ready_at)
         VALUES ($1, $2, true, now() + $3::interval) RETURNING id",
    )
    .bind(kind)
    .bind(source_id)
    .bind(wait)
    .fetch_one(pool)
    .await?)
}

async fn item_exists(pool: &PgPool, id: i64) -> anyhow::Result<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM memory.knowledge_items WHERE id = $1)")
            .bind(id)
            .fetch_one(pool)
            .await?,
    )
}

#[test]
fn rest_until_without_a_waiting_item_is_the_backstop() {
    let now = Utc::now();
    assert_eq!(rest_until(None, now), now + KNOWLEDGE_BACKSTOP);
    let soon = now + Span::seconds(90);
    assert_eq!(rest_until(Some(soon), now), soon);
    assert_eq!(
        rest_until(Some(now + Span::days(2)), now),
        now + KNOWLEDGE_BACKSTOP
    );
}

#[tokio::test]
async fn lead_sweep_found_nothing_skips_the_pick_until_a_knowledge_item_changes()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = db.persist().await?;
    let fed = fed(&persist);
    let pool = PgPool::connect(&db.database_url).await?;
    let (_server, service) = embedding_server().await;
    let lease = Duration::from_secs(30);
    let mut upkeep = SweepUpkeep::default();
    assert!(
        lead_sweep(&persist, &service, &mut breaker(), &mut upkeep, lease)
            .await?
            .led()
    );
    assert!(nothing_to_embed(&persist, Utc::now()));
    let kind = kind(&pool).await?;
    let item = waiting_item(&pool, &kind, 1, "0 seconds").await?;
    fed.feed
        .record(crate::store::models::RowChangedTable::Requests, None);
    assert!(
        lead_sweep(&persist, &service, &mut breaker(), &mut upkeep, lease)
            .await?
            .led()
    );
    assert!(
        item_exists(&pool, item).await?,
        "an idle tick read the pick of items to embed"
    );
    fed.feed.record(RowChangedTable::KnowledgeItems, None);
    assert!(
        lead_sweep(&persist, &service, &mut breaker(), &mut upkeep, lease)
            .await?
            .led()
    );
    assert!(
        !item_exists(&pool, item).await?,
        "a knowledge item change did not wake the pick"
    );
    assert!(nothing_to_embed(&persist, Utc::now()));
    pool.close().await;
    db.cleanup().await
}

#[tokio::test]
async fn rest_until_due_with_an_item_in_backoff_wakes_when_it_is_due() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = db.persist().await?;
    let _fed = fed(&persist);
    let pool = PgPool::connect(&db.database_url).await?;
    let kind = kind(&pool).await?;
    waiting_item(&pool, &kind, 1, "10 minutes").await?;
    let now = Utc::now();
    rest_until_due(&persist, persist.fresh_ticket(), now).await?;
    assert!(nothing_to_embed(&persist, now + Span::minutes(9)));
    assert!(!nothing_to_embed(&persist, now + Span::minutes(11)));
    pool.close().await;
    db.cleanup().await
}

#[derive(Debug, Deserialize)]
struct RowChanged {
    table: RowChangedTable,
    id: String,
}

#[tokio::test]
async fn knowledge_item_left_waiting_notifies_and_a_finished_item_stays_silent()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let pool = PgPool::connect(&db.database_url).await?;
    let kind = kind(&pool).await?;
    let finished = waiting_item(&pool, &kind, 1, "0 seconds").await?;
    let mut listener = PgListener::connect(&db.database_url).await?;
    listener.listen("proxy.row_changed").await?;
    sqlx::query("UPDATE memory.knowledge_items SET needs_embedding = false WHERE id = $1")
        .bind(finished)
        .execute(&pool)
        .await?;
    let waiting = waiting_item(&pool, &kind, 2, "0 seconds").await?;
    let notice = listener.recv().await?;
    let changed: RowChanged = serde_json::from_str(notice.payload())?;
    assert_eq!(changed.table, RowChangedTable::KnowledgeItems);
    assert_eq!(changed.id, waiting.to_string());
    pool.close().await;
    db.cleanup().await
}
