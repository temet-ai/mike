use super::*;
use crate::lesson_evidence::found::authored_rows;
use crate::lesson_evidence::reviews;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::test_support::{TestDb, seed_project};

const LESSONS: &str = "INSERT INTO memory.lessons
        (project_id, kind_id, text, stage_id, source_id, topic, created_at, embedding,
         embedding_model, embedded_at)
 SELECT $1, k.id, t.text, 2, s.id, t.topic, now() - t.age, array_fill(0.1::real, ARRAY[768])::vector,
        'test', now()
   FROM (VALUES (1, 'Tag the image first.', 'harvester', 'deploys', interval '3 hours'),
                (2, 'Previously, when a tag was lost, I rebuilt the image.', 'worked_example',
                 'technique:lost-tag', interval '2 hours'),
                (3, 'Push from the main checkout.', 'harvester', 'deploys', interval '1 hour'))
        AS t(n, text, source, topic, age)
   JOIN memory.lesson_sources s ON s.code = t.source
   JOIN memory.lesson_kinds k ON k.code = 'convention'
  ORDER BY t.n RETURNING id";

#[tokio::test]
async fn the_topic_of_a_worked_example_is_offered_neither_live_nor_in_a_learning_example()
-> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = server.acquire().await?;
    let persist = db.persist().await?;
    let path = format!("/topics/{}", uuid::Uuid::new_v4());
    let project = seed_project(persist.pool(), &path).await?;
    let ids: Vec<i64> = sqlx::query_scalar(LESSONS)
        .bind(project)
        .fetch_all(persist.pool())
        .await?;
    let newest = ids[2];
    reviews::authored(&persist, newest, Some("deploys"), None).await;
    let names = |near: &[NearTopic]| near.iter().map(|n| n.topic.clone()).collect::<Vec<_>>();

    let live = persist.lessons().topics_of_near_lessons(&[newest]).await?;
    assert_eq!(names(&live), ["deploys"]);

    let since = Utc::now() - Duration::days(1);
    let rows = authored_rows(&persist, AUTHORED_TOPIC, since).await?;
    let row = rows
        .iter()
        .find(|row| row.id == newest)
        .ok_or_else(|| anyhow::anyhow!("the author's topic was not read"))?;
    assert_eq!(names(&row.near.0), ["deploys"]);
    assert_eq!(live[0].example, "Tag the image first.");
    assert_eq!(row.near.0[0].example, live[0].example);
    assert_eq!(
        of_authored(row).map(|e| e.target),
        Some("deploys".to_owned())
    );
    db.cleanup().await
}

const WEEKS_AGO: &str = "WITH tagging AS (
        INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
        VALUES (gen_random_uuid(), $2, now(), now()) RETURNING id)
    UPDATE memory.lessons
       SET created_at = created_at - interval '30 days',
           session_id = CASE WHEN id = $1 THEN (SELECT id FROM tagging) END
     WHERE project_id = $2";
const TAUGHT: &str = "SELECT t.ask::text FROM decisions.learning_evidence e
   JOIN decisions.learning_texts t ON t.example_id = e.id
  WHERE e.point = 'topic_assign' AND e.source = 'tagged_topic'";

#[tokio::test]
async fn a_topic_tagged_weeks_ago_is_written_again_when_its_question_reads_differently()
-> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = server.acquire().await?;
    let persist = db.persist().await?;
    let pool = persist.pool();
    let project = seed_project(pool, &format!("/topics/{}", uuid::Uuid::new_v4())).await?;
    let ids: Vec<i64> = sqlx::query_scalar(LESSONS)
        .bind(project)
        .fetch_all(pool)
        .await?;
    sqlx::query(WEEKS_AGO)
        .bind(ids[2])
        .bind(project)
        .execute(pool)
        .await?;
    for example in ["Tag the image first.", "Tag the image before the push."] {
        sqlx::query("UPDATE memory.lessons SET text = $2 WHERE id = $1")
            .bind(ids[0])
            .bind(example)
            .execute(pool)
            .await?;
        sync_lesson_examples(&persist).await?;
        let taught: Vec<String> = sqlx::query_scalar(TAUGHT).fetch_all(pool).await?;
        assert_eq!(taught.len(), 1);
        assert!(
            taught[0].contains(&format!("such as: {example}")),
            "{taught:?}"
        );
    }
    db.cleanup().await
}
