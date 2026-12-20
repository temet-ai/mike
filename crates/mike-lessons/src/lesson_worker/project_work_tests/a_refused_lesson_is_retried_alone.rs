use std::time::Duration as StdDuration;

use chrono::Duration;
use serde_json::{Value, json};

use super::embedder::Reply;
use super::support::World;
use crate::store::models::RowChangedTable;

fn refused(world: &Value) -> Vec<(i64, bool)> {
    world
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| {
            (
                entry["attempts"].as_i64().unwrap_or_default(),
                entry["retry_at"].is_null(),
            )
        })
        .collect()
}

#[tokio::test]
async fn lesson_refused_eight_times_is_held_until_its_text_changes() -> anyhow::Result<()> {
    let world = World::new(3, 2).await?;
    let project = world.project("/src/refusal").await?;
    let bad = world.lesson(project, "too long to embed", 30).await?;
    let good = world.lesson(project, "run the check first", 20).await?;
    world
        .embedder
        .reply("too long to embed", Reply::Status(422));

    assert_eq!(world.machines[0].round().await?, [Ok(true)]);
    assert_eq!(world.stage(good).await?, "daily");
    assert_eq!(world.stage(bad).await?, "raw");
    for attempt in 2..=8 {
        let machine = &world.machines[attempt % world.machines.len()];
        assert!(machine.round().await?.is_empty(), "asked before its time");
        world.pass_time(Duration::hours(1)).await?;
        assert_eq!(machine.round().await?, [Ok(false)], "attempt {attempt}");
    }
    let held = world.work(project).await?;
    assert_eq!(refused(&held.refused), [(8, true)]);
    assert_eq!((held.attempts, held.waits), (0, 0));

    world.pass_time(Duration::days(2)).await?;
    let asked = world.embedder.asked().len();
    assert_eq!(
        asked, 9,
        "one for the healthy lesson, eight for the refused one"
    );
    assert!(world.machines[0].round().await?.is_empty());

    let feed = &world.machines[0].worker.feed;
    let before = feed.generation();
    sqlx::query("UPDATE memory.lessons SET text = 'short enough now' WHERE id = $1")
        .bind(bad)
        .execute(world.persist().pool())
        .await?;
    feed.wait_for_change(
        &[RowChangedTable::Lessons],
        before,
        StdDuration::from_secs(5),
    )
    .await;
    assert_eq!(world.machines[0].round().await?, [Ok(true)]);
    assert_eq!(world.stage(bad).await?, "daily");
    assert_eq!(world.promotions(bad).await?, 1);
    assert_eq!(world.work(project).await?.refused, json!([]));
    world.finish().await
}

#[tokio::test]
async fn two_lessons_that_always_fail_let_the_healthy_third_through() -> anyhow::Result<()> {
    let world = World::new(3, 2).await?;
    let project = world.project("/src/always-failing").await?;
    let first = world.lesson(project, "always fails one", 40).await?;
    let second = world.lesson(project, "always fails two", 30).await?;
    let healthy = world.lesson(project, "healthy third", 20).await?;
    world.embedder.reply("always fails", Reply::Status(500));

    for machine in &world.machines {
        assert_eq!(machine.round().await?.len(), 1);
        world.pass_time(Duration::minutes(10)).await?;
    }
    assert_eq!(world.stage(healthy).await?, "daily");
    assert_eq!(world.stage(first).await?, "raw");
    assert_eq!(world.stage(second).await?, "raw");
    let asked: Vec<&str> = world
        .embedder
        .asked()
        .iter()
        .map(|text| match text {
            text if text.contains("one") => "first",
            text if text.contains("two") => "second",
            _ => "healthy",
        })
        .collect();
    assert_eq!(asked, ["first", "second", "healthy", "first"]);
    let work = world.work(project).await?;
    assert_eq!(work.refused, json!([]));
    assert_eq!(
        (work.attempts, work.waits),
        (0, 1),
        "an answer in the pass starts the waits again"
    );
    world.finish().await
}

#[tokio::test]
async fn missing_model_refuses_no_lesson() -> anyhow::Result<()> {
    let world = World::new(1, 2).await?;
    let elsewhere = world.project("/src/missing-model").await?;
    let unserved = world.lesson(elsewhere, "model not installed", 20).await?;
    world
        .embedder
        .reply("model not installed", Reply::Status(404));
    world.machines[0].round().await?;
    let work = world.work(elsewhere).await?;
    assert_eq!(world.stage(unserved).await?, "raw");
    assert_eq!(work.refused, json!([]));
    assert_eq!(work.unanswered[0]["lesson_id"], unserved);
    assert!(work.last_error.is_some_and(|error| error.contains("404")));
    world.finish().await
}
