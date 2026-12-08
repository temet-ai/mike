use crate::store::persistence::web_repo::WebPersist as _;
use std::time::Duration;

use sqlx::postgres::PgListener;

use super::LimitsPatch;
use super::followups_tests::Env;
use crate::change_feed::{ChangeFeed, spawn_change_feed_for_tests};
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;

fn fed(handle: &PersistHandle) -> ChangeFeed {
    let feed = ChangeFeed::new();
    let (_tx, rx) = tokio::sync::broadcast::channel(4);
    spawn_change_feed_for_tests(
        &feed,
        Some(handle),
        rx,
        tokio_util::sync::CancellationToken::new(),
        &tokio_util::task::TaskTracker::new(),
    );
    feed
}

fn other_wall(first: i32) -> i32 {
    if first < 7200 { first + 60 } else { first - 60 }
}

fn wall_limit(wall_seconds: i32) -> LimitsPatch {
    LimitsPatch {
        wall_seconds: Some(wall_seconds),
        ..LimitsPatch::default()
    }
}

#[tokio::test]
async fn engineer_limits_with_a_fed_feed_are_kept_until_the_limits_change() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let here = PersistHandle::connect(&env.db.database_url).await?;
    let feed = fed(&here);
    let first = here.web().wright_engineer_limits().await?.wall_seconds;
    let next = other_wall(first);

    env.persist
        .web()
        .patch_wright_engineer_limits(wall_limit(next))
        .await?;
    assert_eq!(
        here.web().wright_engineer_limits().await?.wall_seconds,
        first
    );

    feed.record(RowChangedTable::WrightFollowupLimits, None);
    assert_eq!(
        here.web().wright_engineer_limits().await?.wall_seconds,
        first
    );

    feed.record(RowChangedTable::WrightEngineerLimits, None);
    assert_eq!(
        here.web().wright_engineer_limits().await?.wall_seconds,
        next
    );
    env.db.cleanup().await
}

#[tokio::test]
async fn engineer_limits_patched_through_the_same_handle_are_read_fresh() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let here = PersistHandle::connect(&env.db.database_url).await?;
    let _feed = fed(&here);
    let first = here.web().wright_engineer_limits().await?.wall_seconds;
    let next = other_wall(first);
    here.web()
        .patch_wright_engineer_limits(wall_limit(next))
        .await?;
    assert_eq!(
        here.web().wright_engineer_limits().await?.wall_seconds,
        next
    );
    env.db.cleanup().await
}

#[tokio::test]
async fn patching_engineer_limits_notifies_the_change_feed() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let mut listener = PgListener::connect(&env.db.database_url).await?;
    listener.listen("proxy.row_changed").await?;
    env.persist
        .web()
        .patch_wright_engineer_limits(wall_limit(900))
        .await?;
    let payload: serde_json::Value = loop {
        let note = tokio::time::timeout(Duration::from_secs(5), listener.recv()).await??;
        let payload: serde_json::Value = serde_json::from_str(note.payload())?;
        if payload["table"] == "wright_engineer_limits" {
            break payload;
        }
    };
    assert_eq!(payload["op"], "UPDATE");
    env.db.cleanup().await
}
