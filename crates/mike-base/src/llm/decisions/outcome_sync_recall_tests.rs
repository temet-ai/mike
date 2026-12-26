use serde_json::json;

use super::outcome_sync_support_tests::{Env, NewRecord, pair};

#[tokio::test]
async fn recall_topic_is_scored_by_the_verdicts_on_the_lessons_it_added() -> anyhow::Result<()> {
    let Some(env) = Env::boot(2).await? else {
        return Ok(());
    };
    let turns = env.turns().await?;
    let lessons = vec![env.lesson().await?, env.lesson().await?];
    let topics = ["deploys", "schemas"].map(str::to_owned).to_vec();
    let requests: Vec<i64> = turns.iter().map(|turn| turn.start_request_id).collect();
    sqlx::query(
        "WITH given AS (
             SELECT * FROM unnest($1::bigint[], $2::text[], $3::bigint[], ARRAY['used', 'ignored'])
                 AS g(lesson_id, topic, request_id, said)),
         named AS (
             UPDATE memory.lessons l SET topic = g.topic FROM given g WHERE l.id = g.lesson_id),
         items AS (
             INSERT INTO memory.supplied_items
                    (session_id, request_id, item_kind, lesson_id, route, item_text)
             SELECT $4, request_id, 'lesson', lesson_id, 'proxy', 'text' FROM given
             RETURNING id, lesson_id)
         INSERT INTO memory.supplied_item_verdicts
                (supplied_item_id, verdict, rationale, model, input_text)
         SELECT items.id, given.said, 'r', 'm', 'i' FROM items JOIN given USING (lesson_id)",
    )
    .bind(&lessons)
    .bind(&topics)
    .bind(&requests)
    .bind(env.session_id)
    .execute(env.handle.pool())
    .await?;
    let mut ids = Vec::new();
    for (turn, topic) in turns.iter().zip(&topics) {
        let mut record = NewRecord::new("recall_topic", "chosen")
            .verdict(json!({"score": 0.8, "mapped_topics": [topic]}));
        record.request_id = Some(turn.start_request_id);
        record.project_id = Some(env.project);
        ids.push(env.record(record).await?);
    }
    assert_eq!(env.sync().await?, 0, "a stored number proves no request");
    sqlx::query(
        "WITH given AS (
             SELECT gen_random_uuid() AS opportunity, gen_random_uuid() AS attempt, g.*
               FROM unnest($1::bigint[], $2::bigint[]) AS g(record_id, request_id)),
         asked AS (
             INSERT INTO decisions.opportunities
                    (id, point, variant, subject_key, group_key, eligibility, first_asked_at,
                     known_until)
             SELECT opportunity, 'recall_topic', 'test_v1', record_id::text, 'g', 'eligible', now(),
                    now()
               FROM given
             RETURNING id),
         answered AS (
             INSERT INTO decisions.attempts
                    (id, opportunity_id, role, origin, outcome, answerer, answerer_revision,
                     asked_at, record_id)
             SELECT given.attempt, asked.id, 'active', 'fresh', 'answered', 'm', '1', now(),
                    given.record_id
               FROM given JOIN asked ON asked.id = given.opportunity
             RETURNING id)
         INSERT INTO decisions.attempt_requests (attempt_id, request_id, how)
         SELECT answered.id, given.request_id, 'request'
           FROM answered JOIN given ON given.attempt = answered.id",
    )
    .bind(&ids)
    .bind(&requests)
    .execute(env.handle.pool())
    .await?;
    assert_eq!(env.sync().await?, 2);
    let source = "recalled_lesson_verdict";
    assert_eq!(env.labels(ids[0]).await?, vec![pair("right", source)]);
    assert_eq!(env.labels(ids[1]).await?, vec![pair("wrong", source)]);
    assert_eq!(env.sync().await?, 0);
    env.finish().await
}
