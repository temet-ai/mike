use chrono::{DateTime, Duration, Utc};
use sqlx::PgConnection;
use sqlx::postgres::PgPoolOptions;

use super::settle::{self, Window};
use super::store::Written;
use super::sweep::{SETTLE_MINUTES, settle_items};
use super::sweep_tests::{bash, held, open, settled, supplied};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::pool_classes::PoolClasses;
use crate::store::persistence::supplied_items::tests::Fixture;

async fn write_as_another_pass(
    on: &mut PgConnection,
    item: i64,
    source: &str,
    at: DateTime<Utc>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.lesson_receipts AS held
                (supplied_item_id, revision, unsettled, available_at, recorded_at, writer, source,
                 source_key, both_ways, checked_at)
         VALUES ($1, 1, 'opportunity_unclear', $3, $3, 'session', $2, 'turn:1', false, $3)
             ON CONFLICT (supplied_item_id) DO UPDATE
            SET revision = held.revision + 1, source = EXCLUDED.source,
                available_at = EXCLUDED.available_at, recorded_at = EXCLUDED.recorded_at,
                checked_at = EXCLUDED.checked_at",
    )
    .bind(item)
    .bind(source)
    .bind(at)
    .execute(on)
    .await?;
    Ok(())
}

async fn waits_for_a_lock(f: &Fixture, pid: i32) -> anyhow::Result<()> {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                                 WHERE pid = $1 AND wait_event_type = 'Lock')",
            )
            .bind(pid)
            .fetch_one(f.handle.pool())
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
async fn settle_items_leaves_the_receipts_that_another_pass_writes_at_the_same_time()
-> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let first = supplied(&f, f.requests[0], "Keep answers short.").await?;
    let next = supplied(&f, f.requests[1], "Keep every answer short.").await?;
    let now = Utc::now() + Duration::hours(1);
    let earlier = now - Duration::minutes(1);
    let mut other = f.handle.pool().begin().await?;
    write_as_another_pass(&mut other, next, "lesson_action_v1", earlier).await?;
    other.commit().await?;

    let mut other = f.handle.pool().begin().await?;
    write_as_another_pass(&mut other, first, settle::LESSON_ACTION, now).await?;
    write_as_another_pass(&mut other, next, settle::LESSON_ACTION, now).await?;
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&f._db.database_url)
        .await?;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&pool)
        .await?;
    let second = PersistHandle::from_pools(PoolClasses::single(pool));
    let pass = tokio::spawn(async move {
        settle_items(&second, &[first, next], now + Duration::milliseconds(20)).await
    });
    waits_for_a_lock(&f, pid).await?;
    other.commit().await?;

    let swept = pass.await??;
    assert_eq!((swept.looked_at, swept.written), (2, 0));
    assert_eq!(held(&f, first).await?, open("opportunity_unclear", 1));
    assert_eq!(held(&f, next).await?, open("opportunity_unclear", 2));
    Ok(())
}

#[tokio::test]
async fn write_receipts_keeps_a_receipt_that_a_later_pass_has_written() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let item = supplied(&f, f.requests[0], "Run `tool check --all`.").await?;
    let began = Utc::now() + Duration::hours(1);
    let closed_before = began - Duration::minutes(SETTLE_MINUTES);
    let lessons = f.handle.lessons();
    let due = lessons
        .receipts_due(1, closed_before, Some(&[item]))
        .await?;
    bash(&f, f.requests[0], "tool check --all").await?;
    settle_items(&f.handle, &[item], began + Duration::seconds(5)).await?;
    assert_eq!(held(&f, item).await?, settled("used", 1));

    let receipt = settle::nothing_to_check("lesson", &Window::default());
    let stale: Vec<Written<'_>> = due
        .iter()
        .map(|due| Written {
            due,
            receipt: &receipt,
        })
        .collect();
    assert_eq!(stale.len(), 1);
    assert!(lessons.write_receipts(&stale, began).await?.is_empty());
    assert_eq!(held(&f, item).await?, settled("used", 1));
    Ok(())
}
