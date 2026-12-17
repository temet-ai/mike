use std::sync::Arc;
use std::time::Duration as StdDuration;

use chrono::Duration;
use futures::future::try_join_all;
use tokio_util::sync::CancellationToken;

use super::embedder::Reply;
use super::support::World;
use crate::lesson_cache::LessonCache;
use crate::lesson_worker::cache_worker;
use crate::lesson_worker::refresh::refresh_lesson_cache_inner;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::project_work::Ready;

fn served(cache: &LessonCache, project: i64) -> Vec<i64> {
    let mut ids: Vec<i64> = cache
        .load_full()
        .for_project(Some(project))
        .iter()
        .map(|lesson| lesson.id)
        .collect();
    ids.sort_unstable();
    ids
}

async fn served_within_five_seconds(
    cache: &LessonCache,
    project: i64,
    lesson: i64,
) -> anyhow::Result<()> {
    let serves = async {
        while !served(cache, project).contains(&lesson) {
            tokio::time::sleep(StdDuration::from_millis(10)).await;
        }
    };
    Ok(tokio::time::timeout(StdDuration::from_secs(5), serves).await?)
}

#[tokio::test]
async fn a_hanging_project_does_not_delay_another_or_the_cache() -> anyhow::Result<()> {
    let world = World::new(1, 50).await?;
    let machine = &world.machines[0];
    let hanging = world.project("/src/hanging").await?;
    let other = world.project("/src/other").await?;
    let stuck = world.lesson(hanging, "held by the embedder", 60).await?;
    let free = world.lesson(other, "answered at once", 10).await?;
    world.embedder.reply("held by the embedder", Reply::Hold);

    crate::mike_state::set_current_boot(machine.executor.boot_id);
    let cache = LessonCache::default();
    let shutdown = CancellationToken::new();
    let loops = [
        tokio::spawn(machine.worker.clone().run(shutdown.clone())),
        tokio::spawn(cache_worker::run(
            machine.persist.clone(),
            cache.clone(),
            machine.worker.feed.clone(),
            machine.worker.toggles.clone(),
            shutdown.clone(),
        )),
    ];
    world
        .embedder
        .wait_until_asked("held by the embedder")
        .await?;
    served_within_five_seconds(&cache, other, free).await?;
    assert_eq!(world.stage(stuck).await?, "raw");
    assert!(world.work(hanging).await?.held);

    world.embedder.release();
    served_within_five_seconds(&cache, hanging, stuck).await?;
    shutdown.cancel();
    for running in loops {
        running.await?;
    }
    world.finish().await
}

#[tokio::test]
async fn an_unreachable_embedder_waits_once_for_all_machines() -> anyhow::Result<()> {
    let world = World::new(5, 50).await?;
    let project = world.project("/src/outage").await?;
    let mut lessons = Vec::new();
    for (text, age) in [("outage one", 40), ("outage two", 30), ("outage three", 20)] {
        lessons.push(world.lesson(project, text, age).await?);
    }
    world.embedder.reply("outage", Reply::Status(503));

    for wait in 1..=7 {
        try_join_all(world.machines.iter().map(|machine| machine.round())).await?;
        try_join_all(world.machines.iter().map(|machine| machine.round())).await?;
        assert_eq!(world.embedder.asked().len(), wait, "wait {wait}");
        let work = world.work(project).await?;
        assert_eq!(work.attempts, 0);
        assert_eq!(usize::try_from(work.waits)?, wait);
        assert!(!work.held);
        assert!(
            work.due_in_secs > 0.0 && work.due_in_secs <= 600.0,
            "due in {}",
            work.due_in_secs
        );
        let next = world.machines[1]
            .persist
            .lessons()
            .next_project_due(Ready::AfterIdle(Duration::minutes(5)))
            .await?;
        assert_eq!(next, Some(work.due_at), "the worker looks again when due");
        world.pass_time(Duration::minutes(10)).await?;
    }

    world.embedder.reply("outage", Reply::Vector);
    try_join_all(world.machines.iter().map(|machine| machine.round())).await?;
    for lesson in &lessons {
        assert_eq!(world.stage(*lesson).await?, "daily");
        assert_eq!(world.promotions(*lesson).await?, 1);
    }
    let work = world.work(project).await?;
    assert_eq!((work.attempts, work.waits), (0, 0));
    assert_eq!(work.unanswered, serde_json::json!([]));
    let empty_runs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM memory.consolidation_runs r
          WHERE NOT EXISTS (SELECT 1 FROM memory.consolidation_actions a WHERE a.run_id = r.id)",
    )
    .fetch_one(world.persist().pool())
    .await?;
    assert_eq!(empty_runs, 0);
    let cache: LessonCache = Arc::default();
    refresh_lesson_cache_inner(world.persist(), &cache).await;
    assert_eq!(served(&cache, project), lessons);
    world.finish().await
}
