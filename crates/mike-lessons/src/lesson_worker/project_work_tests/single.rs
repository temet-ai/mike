use chrono::Duration;

use super::embedder::Reply;
use super::support::World;
use crate::store::persistence::project_work;

async fn merge(world: &World, source: i64, target: i64) -> anyhow::Result<()> {
    let mut tx = world.persist().pool().begin().await?;
    sqlx::query("SELECT 1 FROM projects.projects WHERE id = $1 FOR UPDATE")
        .bind(source)
        .execute(&mut *tx)
        .await?;
    project_work::close(&mut tx, source, "merged").await?;
    sqlx::query("UPDATE memory.lessons SET project_id = $2 WHERE project_id = $1")
        .bind(source)
        .bind(target)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE projects.projects SET merged_into_id = $2, merged_at = now() WHERE id = $1",
    )
    .bind(source)
    .bind(target)
    .execute(&mut *tx)
    .await?;
    Ok(tx.commit().await?)
}

#[tokio::test]
async fn one_lesson_is_promoted_once() -> anyhow::Result<()> {
    let world = World::new(2, 50).await?;
    let [one, two] = &world.machines[..] else {
        anyhow::bail!("two machines");
    };

    let contested = world.project("/src/contested").await?;
    let lesson = world.lesson(contested, "two machines want it", 20).await?;
    let (first, second) = tokio::try_join!(one.claim(), two.claim())?;
    assert_eq!(
        first.len() + second.len(),
        1,
        "one machine gets the project"
    );

    world.pass_time(Duration::minutes(6)).await?;
    assert_eq!(two.round().await?, [Ok(true)], "the claim had expired");
    for late in first.into_iter().chain(second) {
        assert_eq!(one.worker.perform(late).await, Ok(false));
    }
    assert_eq!(world.promotions(lesson).await?, 1);

    let edited = world.project("/src/edited").await?;
    let lesson = world.lesson(edited, "before the edit", 20).await?;
    world.embedder.reply("before the edit", Reply::Hold);
    let (outcome, ()) = tokio::try_join!(one.round(), async {
        world.embedder.wait_until_asked("before the edit").await?;
        sqlx::query("UPDATE memory.lessons SET text = 'after it' WHERE id = $1")
            .bind(lesson)
            .execute(world.persist().pool())
            .await?;
        world.embedder.release();
        Ok(())
    })?;
    assert_eq!(outcome, [Ok(false)]);
    assert_eq!(world.stage(lesson).await?, "raw");
    assert_eq!(world.promotions(lesson).await?, 0);
    assert_eq!(one.round().await?, [Ok(true)]);
    assert_eq!(world.promotions(lesson).await?, 1);

    let source = world.project("/src/merged-away").await?;
    let target = world.project("/src/survivor").await?;
    let lesson = world.lesson(source, "moves with its project", 20).await?;
    let claimed = one.claim().await?;
    merge(&world, source, target).await?;
    for late in claimed {
        assert_eq!(one.worker.perform(late).await, Ok(false));
    }
    assert_eq!(world.promotions(lesson).await?, 0);
    assert_eq!(two.round().await?, [Ok(true)]);
    assert!(one.round().await?.is_empty());
    assert_eq!(world.promotions(lesson).await?, 1);
    let promoted_in: i64 = sqlx::query_scalar(
        "SELECT project_id FROM memory.consolidation_actions WHERE lesson_id = $1",
    )
    .bind(lesson)
    .fetch_one(world.persist().pool())
    .await?;
    assert_eq!(promoted_in, target);
    world.finish().await
}
