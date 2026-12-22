use crate::store::persistence::wright_repo::WrightPersist as _;
use std::time::Duration;

use sqlx::postgres::PgListener;
use uuid::Uuid;

use super::followups_tests::{CHECK, Env};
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

async fn filed(env: &Env) -> anyhow::Result<i64> {
    let (problem, episode) = env.problem(CHECK, true).await?;
    let finding = env.finding(problem, episode).await?;
    let id = env.record("hardening", Some("wire"), finding).await?;
    env.file(id).await?;
    Ok(id)
}

#[tokio::test]
async fn live_handoffs_with_a_fed_feed_keep_an_empty_answer_until_a_followup_changes()
-> anyhow::Result<()> {
    let env = Env::boot().await?;
    let id = filed(&env).await?;
    let here = env.db.persist().await?;
    let feed = fed(&here);
    assert!(here.wright().live_wright_handoffs().await?.is_empty());

    env.hand_off(id).await?;
    assert!(here.wright().live_wright_handoffs().await?.is_empty());

    feed.record(RowChangedTable::WrightRepairs, None);
    assert!(here.wright().live_wright_handoffs().await?.is_empty());

    feed.record(RowChangedTable::WrightFollowups, None);
    assert_eq!(here.wright().live_wright_handoffs().await?.len(), 1);
    env.db.cleanup().await
}

#[tokio::test]
async fn handing_off_a_followup_notifies_the_change_feed() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let id = filed(&env).await?;
    let mut listener = PgListener::connect(&env.db.database_url).await?;
    listener.listen("proxy.row_changed").await?;
    env.persist
        .wright()
        .mark_wright_followup_handed_off(id, Uuid::new_v4(), env.machine)
        .await?;
    let payload: serde_json::Value = loop {
        let note = tokio::time::timeout(Duration::from_secs(5), listener.recv()).await??;
        let payload: serde_json::Value = serde_json::from_str(note.payload())?;
        if payload["table"] == "wright_followups" {
            break payload;
        }
    };
    assert_eq!(payload["id"], id.to_string());
    assert_eq!(payload["op"], "UPDATE");
    env.db.cleanup().await
}

fn filed_limit(daily_filed: i32) -> super::FollowupLimitsPatch {
    super::FollowupLimitsPatch {
        daily_filed: Some(daily_filed),
        ..super::FollowupLimitsPatch::default()
    }
}

#[tokio::test]
async fn followup_limits_with_a_fed_feed_are_kept_until_the_limits_change() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let here = env.db.persist().await?;
    let feed = fed(&here);
    let first = here.wright().wright_followup_limits().await?.daily_filed;

    env.persist
        .wright()
        .patch_wright_followup_limits(&filed_limit(first + 1))
        .await?;
    assert_eq!(
        here.wright().wright_followup_limits().await?.daily_filed,
        first
    );

    feed.record(RowChangedTable::WrightFollowups, None);
    assert_eq!(
        here.wright().wright_followup_limits().await?.daily_filed,
        first
    );

    feed.record(RowChangedTable::WrightFollowupLimits, None);
    assert_eq!(
        here.wright().wright_followup_limits().await?.daily_filed,
        first + 1
    );
    env.db.cleanup().await
}

#[tokio::test]
async fn followup_limits_patched_through_the_same_handle_are_read_fresh() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let here = env.db.persist().await?;
    let _feed = fed(&here);
    let first = here.wright().wright_followup_limits().await?.daily_filed;
    here.wright()
        .patch_wright_followup_limits(&filed_limit(first + 1))
        .await?;
    assert_eq!(
        here.wright().wright_followup_limits().await?.daily_filed,
        first + 1
    );
    env.db.cleanup().await
}

#[tokio::test]
async fn patching_followup_limits_notifies_the_change_feed() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let mut listener = PgListener::connect(&env.db.database_url).await?;
    listener.listen("proxy.row_changed").await?;
    env.persist
        .wright()
        .patch_wright_followup_limits(&filed_limit(4))
        .await?;
    let payload: serde_json::Value = loop {
        let note = tokio::time::timeout(Duration::from_secs(5), listener.recv()).await??;
        let payload: serde_json::Value = serde_json::from_str(note.payload())?;
        if payload["table"] == "wright_followup_limits" {
            break payload;
        }
    };
    assert_eq!(payload["op"], "UPDATE");
    env.db.cleanup().await
}

#[tokio::test]
async fn children_closed_with_a_fed_feed_is_not_asked_again_until_a_followup_changes()
-> anyhow::Result<()> {
    let env = Env::boot().await?;
    let (problem, episode) = env.problem(CHECK, true).await?;
    let finding = env.finding(problem, episode).await?;
    let child = env.record("hardening", Some("wire"), finding).await?;
    env.file(child).await?;
    let root = env.record("root_cause", None, finding).await?;
    env.file(root).await?;
    let here = env.db.persist().await?;
    let feed = fed(&here);
    assert_eq!(
        here.wright().wright_followup_children_closed(root).await?,
        None
    );

    anyhow::ensure!(
        env.persist
            .wright()
            .mark_wright_followup_closed(child, "fixed", "merged")
            .await?
    );
    assert_eq!(
        here.wright().wright_followup_children_closed(root).await?,
        None
    );

    feed.record(RowChangedTable::WrightRepairs, None);
    assert_eq!(
        here.wright().wright_followup_children_closed(root).await?,
        None
    );

    feed.record(RowChangedTable::WrightFollowups, None);
    let issue = 9000 + i32::try_from(child)?;
    assert_eq!(
        here.wright().wright_followup_children_closed(root).await?,
        Some(vec![issue])
    );
    env.db.cleanup().await
}

#[tokio::test]
async fn tracked_followups_with_a_fed_feed_are_not_read_again_until_a_followup_changes()
-> anyhow::Result<()> {
    let env = Env::boot().await?;
    let first = filed(&env).await?;
    let here = env.db.persist().await?;
    let feed = fed(&here);
    assert_eq!(
        tracked(here.wright().tracked_wright_followups().await?),
        vec![first]
    );

    let (problem, episode) = env.problem(CHECK, true).await?;
    let finding = env.finding(problem, episode).await?;
    let second = env.record("hardening", Some("drain"), finding).await?;
    env.file(second).await?;
    assert_eq!(
        tracked(here.wright().tracked_wright_followups().await?),
        vec![first]
    );

    feed.record(RowChangedTable::WrightRepairs, None);
    assert_eq!(
        tracked(here.wright().tracked_wright_followups().await?),
        vec![first]
    );

    feed.record(RowChangedTable::WrightFollowups, None);
    assert_eq!(
        tracked(here.wright().tracked_wright_followups().await?),
        vec![first, second]
    );
    env.db.cleanup().await
}

#[tokio::test]
async fn tracked_followups_closed_through_the_same_handle_are_read_fresh() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    let id = filed(&env).await?;
    let here = env.db.persist().await?;
    let _feed = fed(&here);
    assert_eq!(here.wright().tracked_wright_followups().await?.len(), 1);
    anyhow::ensure!(
        here.wright()
            .mark_wright_followup_closed(id, "fixed", "merged")
            .await?
    );
    assert!(here.wright().tracked_wright_followups().await?.is_empty());
    env.db.cleanup().await
}

#[tokio::test]
async fn open_followups_with_a_fed_feed_are_not_read_again_until_a_followup_changes()
-> anyhow::Result<()> {
    let env = Env::boot().await?;
    let (problem, episode) = env.problem(CHECK, true).await?;
    let finding = env.finding(problem, episode).await?;
    let first = env.record("hardening", Some("wire"), finding).await?;
    let here = env.db.persist().await?;
    let feed = fed(&here);
    let read = here
        .wright()
        .open_wright_followups_with_findings(500)
        .await?;
    assert_eq!(tracked(read.clone()), vec![first]);
    assert!(read.iter().all(|row| row.findings.is_empty()));

    let (problem, episode) = env.problem(CHECK, true).await?;
    let later = env.finding(problem, episode).await?;
    let second = env.record("hardening", Some("drain"), later).await?;
    assert_eq!(
        tracked(
            here.wright()
                .open_wright_followups_with_findings(500)
                .await?
        ),
        vec![first]
    );

    feed.record(RowChangedTable::WrightRepairs, None);
    assert_eq!(
        tracked(
            here.wright()
                .open_wright_followups_with_findings(500)
                .await?
        ),
        vec![first]
    );

    feed.record(RowChangedTable::WrightFollowups, None);
    assert_eq!(
        tracked(
            here.wright()
                .open_wright_followups_with_findings(500)
                .await?
        ),
        vec![first, second]
    );
    env.db.cleanup().await
}

fn tracked(rows: Vec<super::FollowupRow>) -> Vec<i64> {
    rows.into_iter().map(|row| row.id).collect()
}
