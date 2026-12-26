use std::time::Duration;

use chrono::{TimeDelta, Utc};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::store::{commit, start_with};
use super::{RecallTopics, TopicRow, expand, mark_asked, remember, unasked};
use crate::change_feed::ChangeFeed;
use crate::recall_injector::topic::QUESTION_SET;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

struct Reader {
    handle: PersistHandle,
    feed: ChangeFeed,
    tracker: TaskTracker,
    shutdown: CancellationToken,
}

impl Reader {
    async fn start(db: &TestDbHandle) -> anyhow::Result<Self> {
        let handle = db.persist().await?;
        let feed = ChangeFeed::new();
        let tracker = TaskTracker::new();
        let shutdown = CancellationToken::new();
        start_with(&handle, feed.clone(), &tracker, shutdown.clone()).await;
        Ok(Self {
            handle,
            feed,
            tracker,
            shutdown,
        })
    }

    fn topics(&self) -> std::sync::Arc<RecallTopics> {
        self.handle.memo::<RecallTopics>()
    }

    fn generation_changed(&self) {
        self.feed
            .record(RowChangedTable::ChangeGenerations, Some("recall_topics"));
    }

    async fn stop(self) {
        self.shutdown.cancel();
        self.tracker.close();
        self.tracker.wait().await;
    }
}

async fn eventually(check: impl Fn() -> bool) -> bool {
    for _ in 0..200 {
        if check() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    check()
}

fn topics(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

fn mapped_row(project_id: i64, topic: &str, mapped: &str, age: TimeDelta) -> TopicRow {
    TopicRow {
        project_id,
        topic: topic.to_owned(),
        mapped: Some(mapped.to_owned()),
        seen_at: Utc::now() - age,
    }
}

async fn project(handle: &PersistHandle) -> anyhow::Result<i64> {
    let path = format!("/srv/recall-topics-{}", uuid::Uuid::new_v4().simple());
    seed_project(handle.pool(), &path).await
}

#[tokio::test]
async fn recall_topics_survive_new_handle() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let first = Reader::start(&db).await?;
    let project = project(&first.handle).await?;
    remember(&first.handle, project, "deploy", "deploying");
    mark_asked(&first.handle, project, &topics(&["zzz"]));
    assert!(eventually(|| first.topics().pending() == 0).await);
    first.stop().await;

    let second = Reader::start(&db).await?;
    assert_eq!(
        expand(&second.handle, project, &topics(&["deploy"])),
        topics(&["deploy", "deploying"])
    );
    assert_eq!(
        unasked(&second.handle, project, &topics(&["zzz", "new"])),
        topics(&["new"])
    );
    second.stop().await;
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn recall_request_path_makes_no_db_call() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let reader = Reader::start(&db).await?;
    let project = project(&reader.handle).await?;
    remember(&reader.handle, project, "deploy", "deploying");
    mark_asked(&reader.handle, project, &topics(&["zzz"]));
    assert!(eventually(|| reader.topics().pending() == 0).await);
    reader.handle.pool().close().await;
    assert_eq!(
        expand(&reader.handle, project, &topics(&["deploy"])),
        topics(&["deploy", "deploying"])
    );
    assert_eq!(
        unasked(&reader.handle, project, &topics(&["zzz", "new"])),
        topics(&["new"])
    );
    reader.stop().await;

    let offline = sqlx::postgres::PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(50))
        .connect_lazy("postgres://127.0.0.1:1/recall_topics_offline")?;
    let offline = PersistHandle::from_pools(
        crate::store::persistence::pool_classes::PoolClasses::single(offline),
    );
    remember(&offline, 7, "deploy", "deploying");
    assert_eq!(
        expand(&offline, 7, &topics(&["deploy"])),
        topics(&["deploy", "deploying"])
    );
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn recall_topics_two_running_readers_see_each_others_mapping() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let writer = Reader::start(&db).await?;
    let reader = Reader::start(&db).await?;
    let project = project(&writer.handle).await?;
    remember(&writer.handle, project, "deploy", "deploying");
    assert!(eventually(|| writer.topics().pending() == 0).await);
    reader.generation_changed();
    let reached = eventually(|| {
        expand(&reader.handle, project, &topics(&["deploy"])) == topics(&["deploy", "deploying"])
    })
    .await;
    assert!(reached, "the running reader never saw the other's mapping");
    writer.stop().await;
    reader.stop().await;
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn recall_merge_older_positive_reaches_running_reader() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let reader = Reader::start(&db).await?;
    let project = project(&reader.handle).await?;
    commit(
        &reader.handle,
        &[mapped_row(project, "fresh", "now", TimeDelta::zero())],
    )
    .await?;
    reader.generation_changed();
    assert!(eventually(|| reader.topics().get(project, "fresh", Utc::now()).is_some()).await);
    sqlx::query(
        "INSERT INTO memory.recall_topics (project_id, topic, mapped, seen_at, policy)
         VALUES ($1, 'merged', 'copied', now() - interval '3 hours', $2),
                ($1, 'outdated', 'copied', now() - interval '3 hours', 'an earlier question')",
    )
    .bind(project)
    .bind(QUESTION_SET)
    .execute(reader.handle.pool())
    .await?;
    reader.generation_changed();
    let reached = eventually(|| {
        expand(&reader.handle, project, &topics(&["merged"])) == topics(&["merged", "copied"])
    })
    .await;
    assert!(
        reached,
        "an older merged mapping never reached the running reader"
    );
    assert_eq!(
        expand(&reader.handle, project, &topics(&["outdated"])),
        topics(&["outdated"]),
        "an answer to an earlier question set is not used"
    );
    reader.stop().await;
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn recall_out_of_order_commits_reach_running_reader() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let reader = Reader::start(&db).await?;
    let other = db.persist().await?;
    let project = project(&other).await?;
    commit(
        &other,
        &[mapped_row(project, "later", "second", TimeDelta::zero())],
    )
    .await?;
    reader.generation_changed();
    assert!(eventually(|| reader.topics().get(project, "later", Utc::now()).is_some()).await);
    commit(
        &other,
        &[mapped_row(
            project,
            "earlier",
            "first",
            TimeDelta::minutes(5),
        )],
    )
    .await?;
    reader.generation_changed();
    let reached = eventually(|| {
        expand(&reader.handle, project, &topics(&["earlier", "later"]))
            == topics(&["earlier", "later", "first", "second"])
    })
    .await;
    assert!(
        reached,
        "the earlier-stamped commit never reached the running reader"
    );
    reader.stop().await;
    db.cleanup().await?;
    Ok(())
}
