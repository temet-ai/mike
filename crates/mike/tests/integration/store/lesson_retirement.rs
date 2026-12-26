use mike::store::persistence::PersistHandle;
use mike::store::persistence::lessons_repo::LessonsPersist as _;
use mike::store::persistence::test_support;

use super::lesson_relations::{lesson, retired, supply_in_sessions};
use crate::test_db::TestDb;

pub(super) async fn saving_session(handle: &PersistHandle, project: i64) -> anyhow::Result<i64> {
    let (pool, session) = (handle.pool(), uuid::Uuid::new_v4().to_string());
    let request =
        test_support::seed_captured_request(pool, &session, project, "primary", b"{}").await?;
    Ok(
        sqlx::query_scalar("SELECT session_id FROM requests.requests WHERE id = $1")
            .bind(request)
            .fetch_one(pool)
            .await?,
    )
}

#[tokio::test]
async fn a_lesson_held_and_sent_anyway_or_judged_by_our_own_model_is_not_retired()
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
    let ours = lesson(&handle, project, "Numbat traces are kept for one week.").await?;
    for lesson in [chosen, tried, ours] {
        supply_in_sessions(pool, project, lesson, &["ignored"; 12]).await?;
    }
    sqlx::query("UPDATE memory.supplied_items SET chance = 0.05 WHERE lesson_id = $1")
        .bind(tried)
        .execute(pool)
        .await?;
    sqlx::query(
        "UPDATE memory.supplied_item_verdicts v SET model = 'local/qwen3-4b-decisions-2'
           FROM memory.supplied_items i
          WHERE i.id = v.supplied_item_id AND i.lesson_id = $1",
    )
    .bind(ours)
    .execute(pool)
    .await?;

    let lessons = handle.lessons();
    lessons
        .retire_lessons_by_outcome(&mut *lessons.pool().acquire().await?, 10, 0.15)
        .await?;

    assert_eq!(retired(pool, chosen).await?.0.as_deref(), Some("outcome"));
    assert_eq!(retired(pool, tried).await?.0, None);
    assert_eq!(retired(pool, ours).await?.0, None);
    pool.close().await;
    db.cleanup().await
}
