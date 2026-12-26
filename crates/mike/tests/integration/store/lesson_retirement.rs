use mike::store::persistence::lessons_repo::LessonsPersist as _;
use mike::store::persistence::test_support;

use super::lesson_relations::{lesson, retired, supply_in_sessions};
use crate::test_db::TestDb;

#[tokio::test]
async fn a_lesson_that_was_held_and_sent_anyway_is_not_retired_for_being_ignored()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let handle = db.persist().await?;
    let pool = handle.pool();
    let path = format!("lesson-let-through-{}", uuid::Uuid::new_v4());
    let project = test_support::seed_project(pool, &path).await?;
    let chosen = lesson(&handle, project, "Bilby fixtures go into their own folder.").await?;
    let tried = lesson(&handle, project, "Potoroo logs are read from the end.").await?;
    for lesson in [chosen, tried] {
        supply_in_sessions(pool, project, lesson, &["ignored"; 12]).await?;
    }
    sqlx::query("UPDATE memory.supplied_items SET chance = 0.05 WHERE lesson_id = $1")
        .bind(tried)
        .execute(pool)
        .await?;

    let lessons = handle.lessons();
    lessons
        .retire_lessons_by_outcome(&mut *lessons.pool().acquire().await?, 10, 0.15)
        .await?;

    assert_eq!(retired(pool, chosen).await?.0.as_deref(), Some("outcome"));
    assert_eq!(retired(pool, tried).await?.0, None);
    pool.close().await;
    db.cleanup().await
}
